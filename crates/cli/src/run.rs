//! `wot run "<prompt>"`: run the agent in-process against the current directory.
//!
//! Interim until the daemon exists: this embeds the core directly. Once `wot-daemon`
//! lands, this command becomes a thin client over its socket.

use std::collections::HashMap;
use std::io::{IsTerminal, Read, Write};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use clap::Args;
use futures_util::future::BoxFuture;
use serde_json::Value;
use tokio::sync::broadcast::{self, error::RecvError};
use tokio_util::sync::CancellationToken;
use wot_core::agent::{Agent, AgentConfig, Approver, AutoApprover, TurnOutcome};
use wot_core::credentials;
use wot_core::journal::{Committed, Journal};
use wot_core::llm::openai::OpenAiCompat;
use wot_core::settings::SettingsStore;
use wot_core::store::Store;
use wot_protocol::{ApprovalDecision, BotId, PendingApproval, SessionEvent, SessionId};

use crate::{auth, ui};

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
    /// Approve every tool call without asking
    #[arg(short, long)]
    yes: bool,
    /// Max model steps before the session pauses
    #[arg(long, default_value_t = 40)]
    max_steps: u32,
}

struct TtyApprover;

impl Approver for TtyApprover {
    fn decide<'a>(&'a self, approval: &'a PendingApproval) -> BoxFuture<'a, ApprovalDecision> {
        let tool = approval.tool.clone();
        let summary = approval.summary.clone();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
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
            })
            .await
            .unwrap_or(ApprovalDecision::Deny)
        })
    }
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

/// Streams committed events to the terminal until the turn ends.
async fn print_events(mut rx: broadcast::Receiver<Committed>, session: SessionId) -> Totals {
    let mut calls: HashMap<String, (String, Value)> = HashMap::new();
    let mut totals = Totals::default();
    let mut at_line_start = true;
    loop {
        let c = match rx.recv().await {
            Ok(c) if c.session == session => c,
            Ok(_) | Err(RecvError::Lagged(_)) => continue,
            Err(RecvError::Closed) => break,
        };
        match c.event {
            SessionEvent::AssistantTextDelta { text, .. } => {
                out!("{text}");
                let _ = std::io::stdout().flush();
                at_line_start = text.ends_with('\n');
            }
            SessionEvent::AssistantMessageDone { .. } => {
                if !at_line_start {
                    outln!();
                    at_line_start = true;
                }
            }
            SessionEvent::ToolCallStarted {
                call, tool, args, ..
            } => {
                calls.insert(call.0, (tool, args));
            }
            SessionEvent::ToolCallFinished {
                call, ok, output, ..
            } => {
                let (tool, args) = calls.remove(&call.0).unwrap_or_default();
                let mark = if ok { ui::green("⏺") } else { ui::red("✗") };
                outln!(
                    "{mark} {} {}",
                    ui::bold(&tool),
                    ui::dim(&one_line(&tool, &args))
                );
                print_output(&output, ok);
            }
            SessionEvent::Usage { spend, .. } => {
                totals.input += spend.input_tokens;
                totals.output += spend.output_tokens;
                totals.cached += spend.cached_tokens;
            }
            SessionEvent::TurnFailed { message, .. } => {
                eprintln!("{} {message}", ui::red("turn failed:"));
                break;
            }
            SessionEvent::Paused { reason } => {
                eprintln!("{} {reason:?}", ui::yellow("paused:"));
                break;
            }
            SessionEvent::TurnCompleted { .. } => break,
            _ => {}
        }
    }
    totals
}

pub async fn run(args: RunArgs) -> Result<ExitCode> {
    let key = auth::require_key()?;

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

    let data_dir = credentials::data_dir();
    std::fs::create_dir_all(&data_dir)
        .with_context(|| format!("creating {}", data_dir.display()))?;
    let db = data_dir.join("wot.db");
    let journal = Arc::new(Journal::new(
        Store::open(&db).with_context(|| format!("opening {}", db.display()))?,
    ));
    let session = journal.store().create_session(&BotId("default".into()))?;

    let workspace = std::env::current_dir().context("reading the current directory")?;
    let settings = SettingsStore::default_location().load()?;
    let models = if args.model.is_empty() {
        vec![settings.model_or_fallback()]
    } else {
        args.model.clone()
    };
    let mut cfg = AgentConfig::new(models.clone(), &workspace);
    cfg.max_steps = args.max_steps;
    let effort = match args.effort {
        Some(e) => e.into_effort(),
        None => settings.default_effort,
    };
    cfg.effort = effort;

    let approver: Arc<dyn Approver> = if args.yes {
        Arc::new(AutoApprover(ApprovalDecision::ApproveOnce))
    } else if std::io::stdin().is_terminal() {
        Arc::new(TtyApprover)
    } else {
        eprintln!(
            "{}",
            ui::yellow(
                "stdin is not a terminal and --yes was not given: tool calls will be denied."
            )
        );
        Arc::new(AutoApprover(ApprovalDecision::Deny))
    };

    let chat_url = format!("{}/openai/v1/chat/completions", auth::go_root());
    let llm = Arc::new(OpenAiCompat::new(chat_url, key.key));
    let agent = Agent::new(journal.clone(), llm, approver, cfg);

    outln!(
        "{} {} {}",
        ui::dim("model"),
        models.join(" → "),
        ui::dim(&format!(
            "{}· {}",
            effort.map(|e| format!("· effort {e} ")).unwrap_or_default(),
            workspace.display()
        ))
    );

    let printer = tokio::spawn(print_events(journal.subscribe(), session.clone()));

    let cancel = CancellationToken::new();
    let on_ctrl_c = cancel.clone();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            on_ctrl_c.cancel();
        }
    });

    let outcome = agent
        .run_turn(&session, &prompt, &SessionId::new().0, &cancel)
        .await?;
    let totals = tokio::time::timeout(Duration::from_secs(3), printer)
        .await
        .ok()
        .and_then(Result::ok);

    if let Some(t) = totals {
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
    Ok(match outcome {
        TurnOutcome::Completed => ExitCode::SUCCESS,
        TurnOutcome::Cancelled => ExitCode::from(130),
        _ => ExitCode::FAILURE,
    })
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
}
