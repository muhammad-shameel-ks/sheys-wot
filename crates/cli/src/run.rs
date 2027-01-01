//! `wot run "<prompt>"`: send one message to the daemon and render the live event stream.
//!
//! The CLI holds no state of its own. It creates (or continues) a session, subscribes,
//! sends the message, prints deltas as they arrive, and answers approval cards.

use std::collections::HashMap;
use std::io::{IsTerminal, Read, Write};
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use clap::Args;
use serde_json::Value;
use wot_client::{Client, ClientError};
use wot_core::settings::SettingsStore;
use wot_protocol::{
    ApprovalDecision, BotId, Op, ServerMessage, SessionEvent, SessionId, TurnOptions,
};

use crate::auth::mode_name;
use crate::{auth, daemon_ctl, ui};

#[derive(Args)]
pub struct RunArgs {
    /// The prompt (reads stdin when omitted and stdin is piped)
    prompt: Vec<String>,
    /// Model id; repeat to build a fallback chain (tried in order on 429/5xx).
    /// Defaults to the model chosen with `wot models`.
    #[arg(short, long)]
    model: Vec<String>,
    /// Thinking effort for this run (defaults to the one saved by `wot models` / `wot effort`)
    #[arg(short, long, value_enum)]
    effort: Option<auth::EffortArg>,
    /// Approval mode for this run (defaults to the one saved by `wot mode`)
    #[arg(long, value_enum)]
    mode: Option<auth::ModeArg>,
    /// Approve every tool call that still asks, without prompting (for scripts)
    #[arg(short, long)]
    yes: bool,
    /// Max model steps before the session pauses
    #[arg(long)]
    max_steps: Option<u32>,
    /// Continue the most recent session for this directory instead of starting a new one
    #[arg(short = 'c', long = "continue")]
    continue_last: bool,
    /// Continue a specific session (see `wot sessions`)
    #[arg(long, conflicts_with = "continue_last")]
    session: Option<String>,
}

fn prompt_approval(tool: &str, summary: &str) -> ApprovalDecision {
    let _ = cliclack::log::warning(format!("{tool} wants to:\n{summary}"));
    cliclack::select("Allow?")
        .item(ApprovalDecision::ApproveOnce, "Yes", "just this once")
        .item(
            ApprovalDecision::ApproveForSession,
            "Yes, and don't ask again",
            format!("for {tool} in this session"),
        )
        .item(ApprovalDecision::Deny, "No", "tell the model it was denied")
        .interact()
        .unwrap_or(ApprovalDecision::Deny)
}

fn one_line(tool: &str, args: &Value) -> String {
    let field = match tool {
        "bash" => "command",
        _ => "path",
    };
    let s = args.get(field).and_then(Value::as_str).unwrap_or("");
    let s = s.lines().next().unwrap_or("");
    let mut out: String = s.chars().take(100).collect();
    if s.chars().count() > 100 {
        out.push('…');
    }
    out
}

fn print_output(output: &str, ok: bool) {
    const MAX_LINES: usize = 8;
    let lines: Vec<&str> = output.trim_end().lines().collect();
    for l in lines.iter().take(MAX_LINES) {
        let l: String = l.chars().take(160).collect();
        outln!("  {}", if ok { ui::dim(&l) } else { ui::red(&l) });
    }
    if lines.len() > MAX_LINES {
        outln!(
            "  {}",
            ui::dim(&format!("… {} more lines", lines.len() - MAX_LINES))
        );
    }
}

#[derive(Default)]
struct Totals {
    input: u64,
    output: u64,
    cached: u64,
}

/// Renders session events; returns an exit code when the turn is over.
#[derive(Default)]
struct Printer {
    calls: HashMap<String, (String, Value)>,
    totals: Totals,
    at_line_start: bool,
}

impl Printer {
    fn new() -> Self {
        Self {
            at_line_start: true,
            ..Self::default()
        }
    }

    fn handle(&mut self, event: SessionEvent) -> Option<ExitCode> {
        match event {
            SessionEvent::AssistantTextDelta { text, .. } => {
                out!("{text}");
                let _ = std::io::stdout().flush();
                self.at_line_start = text.ends_with('\n');
            }
            SessionEvent::AssistantMessageDone { .. } => {
                if !self.at_line_start {
                    outln!();
                    self.at_line_start = true;
                }
            }
            SessionEvent::ToolCallStarted {
                call, tool, args, ..
            } => {
                self.calls.insert(call.0, (tool, args));
            }
            SessionEvent::ToolCallFinished {
                call, ok, output, ..
            } => {
                let (tool, args) = self.calls.remove(&call.0).unwrap_or_default();
                if tool == "react" {
                    // Low-key: just the emoji, no tool block.
                    if ok && let Some(emoji) = args["emoji"].as_str() {
                        outln!("{}", emoji.trim());
                    }
                    return None;
                }
                if tool == "todo" && ok {
                    for t in args["todos"].as_array().into_iter().flatten() {
                        let mark = match t["status"].as_str() {
                            Some("done") => ui::green("✓"),
                            Some("in_progress") => ui::bold("▸"),
                            _ => ui::dim("○"),
                        };
                        outln!("  {mark} {}", t["text"].as_str().unwrap_or_default());
                    }
                    return None;
                }
                let mark = if ok { ui::green("⏺") } else { ui::red("✗") };
                outln!(
                    "{mark} {} {}",
                    ui::bold(&tool),
                    ui::dim(&one_line(&tool, &args))
                );
                print_output(&output, ok);
            }
            SessionEvent::Usage { spend, .. } => {
                self.totals.input += spend.input_tokens;
                self.totals.output += spend.output_tokens;
                self.totals.cached += spend.cached_tokens;
            }
            SessionEvent::MediaDropped { model, kinds, .. } => {
                eprintln!(
                    "{} {} for {model} (the provider refused them; the files stay reachable by path)",
                    ui::yellow("left out:"),
                    kinds.join(", ")
                );
            }
            SessionEvent::TurnCompleted { .. } => return Some(ExitCode::SUCCESS),
            SessionEvent::TurnFailed { message, .. } => {
                if message == "cancelled" {
                    eprintln!("{}", ui::yellow("cancelled"));
                    return Some(ExitCode::from(130));
                }
                eprintln!("{} {message}", ui::red("turn failed:"));
                return Some(ExitCode::FAILURE);
            }
            SessionEvent::Paused { reason } => {
                eprintln!(
                    "{} {reason:?}  (continue with `wot run -c \"…\"`)",
                    ui::yellow("paused:")
                );
                return Some(ExitCode::FAILURE);
            }
            _ => {}
        }
        None
    }

    fn footer(&self, session: &SessionId) {
        let t = &self.totals;
        let cached = if t.cached > 0 {
            format!(" ({} cached)", t.cached)
        } else {
            String::new()
        };
        outln!(
            "{}",
            ui::dim(&format!(
                "tokens in {} · out {}{cached} · session {session}",
                t.input, t.output
            ))
        );
    }
}

async fn pick_session(
    client: &mut Client,
    args: &RunArgs,
    workspace: &str,
) -> Result<(SessionId, bool)> {
    if let Some(id) = &args.session {
        return Ok((SessionId(id.clone()), true));
    }
    if args.continue_last {
        let ServerMessage::Sessions { sessions, .. } = client.request(Op::ListSessions).await?
        else {
            bail!("unexpected reply from the daemon");
        };
        // Newest first; match on the canonical directory the daemon recorded.
        if let Some(s) = sessions
            .into_iter()
            .find(|s| s.workspace.as_deref() == Some(workspace))
        {
            return Ok((s.id, true));
        }
        eprintln!(
            "{}",
            ui::dim("no earlier session for this directory; starting a new one")
        );
    }
    let bot = default_bot(client).await?;
    match client
        .request(Op::CreateSession {
            bot,
            workspace: Some(workspace.to_owned()),
        })
        .await?
    {
        ServerMessage::SessionCreated { session, .. } => Ok((session, false)),
        other => bail!("unexpected reply from the daemon: {other:?}"),
    }
}

/// Print the live event stream of `session` until its turn ends, answering approval and secret
/// requests. `yes` approves every request without asking.
pub(crate) async fn follow(
    client: &mut Client,
    session: &SessionId,
    yes: bool,
) -> Result<ExitCode> {
    let interactive = std::io::stdin().is_terminal();
    if !yes && !interactive {
        eprintln!(
            "{}",
            ui::yellow(
                "stdin is not a terminal and --yes was not given: tool calls will be denied."
            )
        );
    }

    let mut printer = Printer::new();
    let mut interrupts = 0;
    let code = loop {
        let msg = tokio::select! {
            m = client.recv() => m,
            _ = tokio::signal::ctrl_c() => {
                interrupts += 1;
                if interrupts > 1 {
                    return Ok(ExitCode::from(130));
                }
                eprintln!("{}", ui::dim("cancelling… (press Ctrl-C again to quit now)"));
                client.send(Op::Cancel { session: session.clone() }).await?;
                continue;
            }
        };
        match msg {
            Ok(ServerMessage::Delta { event, .. }) => {
                if let SessionEvent::ApprovalRequested { approval } = &event {
                    let decision = if yes {
                        ApprovalDecision::ApproveOnce
                    } else if interactive {
                        let (tool, summary) = (approval.tool.clone(), approval.summary.clone());
                        tokio::task::spawn_blocking(move || prompt_approval(&tool, &summary))
                            .await
                            .unwrap_or(ApprovalDecision::Deny)
                    } else {
                        ApprovalDecision::Deny
                    };
                    client
                        .send(Op::Approve {
                            approval: approval.id.clone(),
                            decision,
                        })
                        .await?;
                }
                if let SessionEvent::PairingRequested { request } = &event
                    && interactive
                    && let Err(e) = crate::remote::show_code(Some(request.id.clone())).await
                {
                    outln!("{e}");
                }
                if let SessionEvent::SecretRequested { request } = &event {
                    // Typed hidden, sent to the daemon, never printed or logged.
                    let value = if interactive {
                        let (name, why) = (request.name.clone(), request.description.clone());
                        tokio::task::spawn_blocking(move || {
                            let _ = cliclack::log::info(format!("The wot needs {name}: {why}"));
                            cliclack::password(format!("Value for {name} (empty to decline)"))
                                .mask('▪')
                                .allow_empty()
                                .interact()
                                .ok()
                                .filter(|v| !v.trim().is_empty())
                        })
                        .await
                        .ok()
                        .flatten()
                    } else {
                        None
                    };
                    client
                        .send(Op::SubmitSecret {
                            session: session.clone(),
                            request: request.id.clone(),
                            value: value.map(wot_protocol::SecretValue),
                            autonomous: false,
                            hosts: None,
                        })
                        .await?;
                }
                if let Some(code) = printer.handle(event) {
                    break code;
                }
            }
            Ok(ServerMessage::Error { message, .. }) => bail!("{message}"),
            Ok(_) => {}
            Err(ClientError::Closed) => bail!("the daemon closed the connection"),
            Err(e) => return Err(e.into()),
        }
    };
    printer.footer(session);
    Ok(code)
}

/// The wot quick chats and `wot run` use: the one chosen with `wot default-bot`.
pub(crate) async fn default_bot(client: &mut Client) -> Result<BotId> {
    match client.request(Op::ListBots).await? {
        ServerMessage::Bots { bots, .. } => Ok(bots
            .into_iter()
            .find(|b| b.is_default)
            .map_or_else(|| BotId("default".into()), |b| b.id)),
        other => bail!("unexpected reply from the daemon: {other:?}"),
    }
}

pub async fn run(args: RunArgs) -> Result<ExitCode> {
    let prompt = if args.prompt.is_empty() {
        if std::io::stdin().is_terminal() {
            bail!("no prompt given; try: wot run \"explain this repo\"");
        }
        let mut s = String::new();
        std::io::stdin()
            .read_to_string(&mut s)
            .context("reading the prompt from stdin")?;
        s
    } else {
        args.prompt.join(" ")
    };
    let prompt = prompt.trim().to_owned();
    if prompt.is_empty() {
        bail!("the prompt is empty");
    }

    let workspace = std::env::current_dir()
        .and_then(std::fs::canonicalize)
        .context("reading the current directory")?;
    let workspace_str = workspace.to_string_lossy().into_owned();

    let mut client = daemon_ctl::connect_or_start().await?;
    let (session, continuing) = pick_session(&mut client, &args, &workspace_str).await?;

    client
        .request(Op::Subscribe {
            session: session.clone(),
            since_seq: None,
        })
        .await?;
    let history = match client.recv().await? {
        ServerMessage::Snapshot { session: snap, .. } => snap.messages.len(),
        other => bail!("expected a snapshot, got {other:?}"),
    };

    // What the daemon will use, for display only (it resolves the same settings itself).
    let settings = SettingsStore::default_location().load()?;
    let models = if args.model.is_empty() {
        vec![settings.model_or_fallback()]
    } else {
        args.model.clone()
    };
    let effort = match args.effort {
        Some(e) => e.into_effort(),
        None => settings.default_effort,
    };
    let mode = args
        .mode
        .map(auth::ModeArg::into_mode)
        .or(settings.default_mode)
        .unwrap_or(wot_protocol::ApprovalMode::Ask);
    outln!(
        "{} {} {}",
        ui::dim("model"),
        models.join(" → "),
        ui::dim(&format!(
            "{}· {} · {}",
            effort.map(|e| format!("· effort {e} ")).unwrap_or_default(),
            mode_name(mode),
            workspace.display()
        ))
    );
    if continuing {
        outln!(
            "{}",
            ui::dim(&format!(
                "continuing session {session} ({history} messages so far)"
            ))
        );
    }

    let options = TurnOptions {
        models: args.model.clone(),
        effort: args.effort.map(auth::EffortArg::into_choice),
        max_steps: args.max_steps,
        mode: args.mode.map(auth::ModeArg::into_mode),
        ..Default::default()
    };
    let key = SessionId::new().0; // idempotency key: one per invocation
    match client
        .request(Op::SendMessage {
            session: session.clone(),
            text: prompt,
            idempotency_key: key,
            options,
            attachments: Vec::new(),
        })
        .await
    {
        Ok(_) => {}
        Err(ClientError::Server { message, .. }) => bail!("{message}"),
        Err(e) => return Err(e.into()),
    }

    follow(&mut client, &session, args.yes).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn one_line_picks_the_relevant_field_and_truncates() {
        assert_eq!(
            one_line("bash", &json!({"command": "ls -la\nsecond"})),
            "ls -la"
        );
        assert_eq!(one_line("read", &json!({"path": "src/a.rs"})), "src/a.rs");
        assert_eq!(one_line("read", &json!({})), "");
        let long = "x".repeat(300);
        let s = one_line("bash", &json!({ "command": long }));
        assert!(s.chars().count() == 101 && s.ends_with('…'));
    }

    #[test]
    fn printer_reports_the_turn_outcome() {
        use wot_protocol::{PauseReason, TurnId};
        let t = TurnId::new();
        let mut p = Printer::new();
        assert!(
            p.handle(SessionEvent::TurnCompleted { turn: t.clone() })
                .is_some()
        );
        assert!(
            p.handle(SessionEvent::TurnFailed {
                turn: t.clone(),
                message: "boom".into()
            })
            .is_some()
        );
        assert!(
            p.handle(SessionEvent::Paused {
                reason: PauseReason::User
            })
            .is_some()
        );
        assert!(
            p.handle(SessionEvent::AssistantMessageDone { turn: t })
                .is_none()
        );
    }
}
