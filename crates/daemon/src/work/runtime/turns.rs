//! Running coding agents: one CLI session per agent, opened on demand, its events written into
//! the session log, and the rules for messages, cards, stopping and reports.
//!
//! Two locks per agent: `conn` (async) serializes what we ask the CLI to do, `state` (sync)
//! guards the turn and every append. Reading events takes only `state`, so a call waiting on
//! the CLI never stops its events from being read. `state` is never held across an await.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::mpsc;
use tokio::time::Instant;
use wot_core::work::store::{AgentRow, Report};
use wot_core::work::tools::{self, Starter};
use wot_core::work::{
    AgentEvent, AgentOptions, AgentSession, Delivery, McpCommand, OpenSpec, WorkError,
};
use wot_protocol::{
    ApprovalDecision, ApprovalId, Attachment, BotId, EffortChoice, ErrorCode, PendingApproval,
    SessionEvent, SessionId, ToolCallId, TurnId, TurnOptions, WorkQuestion,
};

use crate::Daemon;
use crate::daemon::{OpError, Reply};

/// Streamed text is logged at most this often, or sooner when a lot has piled up.
const FLUSH_AFTER: Duration = Duration::from_millis(60);
const FLUSH_BYTES: usize = 2048;
/// How long an interrupted CLI gets to end its turn before its process is stopped.
const INTERRUPT_GRACE: Duration = Duration::from_secs(10);
const REPORT_CHARS: usize = 4000;

const INSTRUCTIONS: &str = "You are a coding agent in wot Work. Your `wot` MCP tools, when \
present, let you start and follow other coding agents. Whoever started you receives your last \
message when your turn ends, so end with a short account of what you did.";

pub(crate) struct Agent {
    session: SessionId,
    conn: tokio::sync::Mutex<Option<Conn>>,
    state: Mutex<State>,
}

struct Conn {
    cli: Arc<dyn AgentSession>,
    options: AgentOptions,
    epoch: u64,
}

struct State {
    log: Log,
    /// The CLI's own sub-agents, by its id for them.
    children: HashMap<String, Log>,
    /// The running turn's message reached the CLI, so its events count.
    sent: bool,
    cancel: bool,
    /// Counts turns, so a late task can tell whether its turn is still the current one.
    generation: u64,
    /// Which process events are accepted from.
    epoch: u64,
    /// That process ended.
    dead: bool,
    /// Archived or wiped: nothing more is written.
    closed: bool,
    approvals: HashMap<ApprovalId, String>,
    questions: HashSet<String>,
    /// Queued messages being steered into the running turn right now.
    steering: HashSet<String>,
}

/// Writes one session's transcript.
struct Log {
    session: SessionId,
    turn: Option<TurnId>,
    last_turn: TurnId,
    text: String,
    /// Text was logged that no `AssistantMessageDone` closed yet.
    open_message: bool,
    /// Running tool calls by the CLI's id.
    calls: HashMap<String, (ToolCallId, TurnId)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum End {
    Completed,
    Interrupted,
    Failed(String),
}

impl Log {
    fn new(session: SessionId) -> Self {
        Self {
            session,
            turn: None,
            last_turn: TurnId::new(),
            text: String::new(),
            open_message: false,
            calls: HashMap::new(),
        }
    }

    fn append(&self, d: &Daemon, event: SessionEvent) {
        if let Err(e) = d.journal.append(&self.session, &event, None) {
            tracing::warn!(session = %self.session, error = %e, "could not log a work event");
        }
    }

    /// The turn an event belongs to.
    fn id(&self) -> TurnId {
        self.turn.clone().unwrap_or_else(|| self.last_turn.clone())
    }

    fn begin(&mut self, turn: TurnId) {
        self.last_turn = turn.clone();
        self.turn = Some(turn);
    }

    /// Write buffered text. Unless `all`, keep the last unfinished word, so a secret split
    /// between two chunks is still seen whole when scrubbing.
    fn flush(&mut self, d: &Daemon, all: bool) {
        let end = if all {
            self.text.len()
        } else {
            match self.text.rfind(char::is_whitespace) {
                Some(i) => i + self.text[i..].chars().next().map_or(1, char::len_utf8),
                None => return,
            }
        };
        if end == 0 {
            return;
        }
        let rest = self.text.split_off(end);
        let text = d.work_scrub(&std::mem::replace(&mut self.text, rest));
        self.open_message = true;
        self.append(
            d,
            SessionEvent::AssistantTextDelta {
                turn: self.id(),
                text,
            },
        );
    }

    fn end_message(&mut self, d: &Daemon) {
        self.flush(d, true);
        if std::mem::take(&mut self.open_message) {
            self.append(d, SessionEvent::AssistantMessageDone { turn: self.id() });
        }
    }

    /// The events a sub-agent and the agent itself write alike.
    fn content(&mut self, d: &Daemon, event: AgentEvent) {
        match event {
            AgentEvent::Text(chunk) => {
                self.text.push_str(&chunk);
                if self.text.len() >= FLUSH_BYTES {
                    self.flush(d, false);
                }
            }
            AgentEvent::TextDone => self.end_message(d),
            AgentEvent::ToolStarted { call, tool, args } => {
                self.end_message(d);
                let id = ToolCallId::new();
                let turn = self.id();
                self.calls.insert(call, (id.clone(), turn.clone()));
                let args = d.work_scrub_json(args);
                self.append(
                    d,
                    SessionEvent::ToolCallStarted {
                        turn,
                        call: id,
                        tool,
                        args,
                    },
                );
            }
            AgentEvent::ToolFinished {
                call,
                ok,
                output,
                diff,
            } => {
                if let Some((id, turn)) = self.calls.remove(&call) {
                    self.append(
                        d,
                        SessionEvent::ToolCallFinished {
                            turn,
                            call: id,
                            ok,
                            output: d.work_scrub(&output),
                            diff: d.work_scrub(&diff),
                        },
                    );
                }
            }
            AgentEvent::Usage(spend) => self.append(
                d,
                SessionEvent::Usage {
                    turn: self.id(),
                    spend,
                },
            ),
            AgentEvent::Todos(mut todos) => {
                for t in &mut todos {
                    t.text = d.work_scrub(&t.text);
                }
                self.append(d, SessionEvent::TodosUpdated { todos });
            }
            _ => {}
        }
    }

    fn finish(&mut self, d: &Daemon, end: &End) {
        self.end_message(d);
        for (_, (call, turn)) in std::mem::take(&mut self.calls) {
            self.append(
                d,
                SessionEvent::ToolCallFinished {
                    turn,
                    call,
                    ok: false,
                    output: "interrupted".into(),
                    diff: String::new(),
                },
            );
        }
        let Some(turn) = self.turn.take() else {
            return;
        };
        let event = match end {
            End::Completed => SessionEvent::TurnCompleted { turn },
            End::Interrupted => SessionEvent::TurnFailed {
                turn,
                message: "cancelled".into(),
            },
            End::Failed(m) => SessionEvent::TurnFailed {
                turn,
                message: d.work_scrub(m),
            },
        };
        self.append(d, event);
    }
}

/// The message that tells whoever started an agent how its turn went.
pub(crate) fn report(
    store: &wot_core::store::Store,
    row: &AgentRow,
    turn: &TurnId,
    end: &End,
) -> Option<Report> {
    let parent = row.parent.clone().filter(|_| !row.native)?;
    let last = store
        .final_assistant_message(&row.session)
        .ok()
        .flatten()
        .unwrap_or_default();
    let (word, body) = match end {
        End::Completed => ("finished", last),
        End::Interrupted => ("failed", format!("Stopped before finishing.\n{last}")),
        End::Failed(m) => ("failed", format!("{m}\n{last}")),
    };
    let mut body: String = body.trim().chars().take(REPORT_CHARS + 1).collect();
    if body.chars().count() > REPORT_CHARS {
        body.pop();
        body.push('…');
    }
    Some(Report {
        key: format!("work-report:{}:{turn}", row.session),
        parent,
        text: format!(
            "[Coding agent \"{}\" ({}) {word}]\n{body}",
            row.title, row.session
        ),
    })
}

impl Daemon {
    /// Secrets are scrubbed from everything a CLI says before it is logged.
    pub(crate) fn work_scrub(&self, text: &str) -> String {
        self.vault.scrub(&self.default_bot(), text)
    }

    fn work_scrub_json(&self, value: serde_json::Value) -> serde_json::Value {
        let raw = value.to_string();
        let clean = self.work_scrub(&raw);
        if clean == raw {
            return value;
        }
        serde_json::from_str(&clean).unwrap_or(serde_json::Value::String(clean))
    }

    fn work_agent_row(&self, session: &SessionId) -> Result<AgentRow, OpError> {
        self.journal
            .store()
            .work_agent(session)?
            .ok_or_else(|| OpError::new(ErrorCode::NotFound, "no such coding agent"))
    }

    /// A coding agent the user or a program may still talk to.
    pub(crate) fn work_talkable(&self, session: &SessionId) -> Result<AgentRow, OpError> {
        let row = self.work_agent_row(session)?;
        let refuse = |m: &str| Err(OpError::new(ErrorCode::BadRequest, m));
        if row.native {
            return refuse("this is a sub-agent's transcript: only its parent agent talks to it");
        }
        if row.archived {
            return refuse("this coding agent was archived");
        }
        Ok(row)
    }

    fn agent_handle(&self, session: &SessionId) -> Arc<Agent> {
        self.work
            .live
            .lock()
            .expect("live agents poisoned")
            .entry(session.clone())
            .or_insert_with(|| {
                Arc::new(Agent {
                    session: session.clone(),
                    conn: tokio::sync::Mutex::new(None),
                    state: Mutex::new(State {
                        log: Log::new(session.clone()),
                        children: HashMap::new(),
                        sent: false,
                        cancel: false,
                        generation: 0,
                        epoch: 0,
                        dead: false,
                        closed: false,
                        approvals: HashMap::new(),
                        questions: HashSet::new(),
                        steering: HashSet::new(),
                    }),
                })
            })
            .clone()
    }

    fn live_agents(&self) -> Vec<Arc<Agent>> {
        self.work
            .live
            .lock()
            .expect("live agents poisoned")
            .values()
            .cloned()
            .collect()
    }

    /// Turns running now, over all coding agents.
    pub(crate) fn work_running(&self) -> usize {
        self.live_agents()
            .iter()
            .filter(|a| a.state().log.turn.is_some())
            .count()
    }

    pub(crate) fn work_is_running(&self, session: &SessionId) -> bool {
        self.agent_handle(session).state().log.turn.is_some()
    }

    /// A message for a coding agent: a new turn when idle, else queued (and with `steer`,
    /// pushed into the running turn). Logged before anything is sent.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn work_message(
        self: &Arc<Self>,
        session: &SessionId,
        text: String,
        key: String,
        options: TurnOptions,
        attachments: Vec<Attachment>,
        own_copies: bool,
        steer: bool,
    ) -> Result<Reply, OpError> {
        let row = self.work_talkable(session)?;
        let store = self.journal.store();
        let agent = self.agent_handle(session);
        let mut state = agent.state();
        if state.closed {
            return Err(OpError::new(
                ErrorCode::BadRequest,
                "this coding agent is being archived",
            ));
        }
        let waiting = store.queued_messages(session)?;
        let known =
            waiting.iter().any(|q| q.id == key) || store.has_idempotency_key(session, &key)?;
        if known {
            drop(state);
            if own_copies {
                self.discard_copies(session, attachments);
            }
            return Ok(Reply::Ack);
        }
        let running = state.log.turn.is_some();
        if !running && waiting.is_empty() {
            self.work_start_turn(&agent, &mut state, row, text, key, options, attachments)?;
            return Ok(Reply::Ack);
        }
        self.queue_options
            .lock()
            .expect("queue options poisoned")
            .insert((session.clone(), key.clone()), options);
        self.journal.append(
            session,
            &SessionEvent::MessageQueued {
                id: key.clone(),
                text,
                attachments,
            },
            None,
        )?;
        drop(state);
        if !running {
            self.work_drain(session, None);
        } else if steer {
            self.work_steer(session, key);
        }
        Ok(Reply::Ack)
    }

    #[allow(clippy::too_many_arguments)]
    fn work_start_turn(
        self: &Arc<Self>,
        agent: &Arc<Agent>,
        state: &mut State,
        row: AgentRow,
        text: String,
        key: String,
        options: TurnOptions,
        attachments: Vec<Attachment>,
    ) -> Result<(), OpError> {
        let store = self.journal.store();
        let wanted = AgentOptions {
            model: options.models.first().cloned().or(row.model),
            effort: match options.effort {
                Some(EffortChoice::Auto) => None,
                Some(e) => Some(e),
                None => row.effort,
            },
            mode: options.mode.unwrap_or(row.mode),
        };
        store.set_work_options(
            &row.session,
            wanted.model.as_deref(),
            wanted.effort,
            wanted.mode,
        )?;
        let turn = TurnId::new();
        self.journal.append(
            &row.session,
            &SessionEvent::UserMessage {
                turn: turn.clone(),
                text: text.clone(),
                attachments: attachments.clone(),
            },
            Some(&key),
        )?;
        state.log.begin(turn);
        state.sent = false;
        state.cancel = false;
        state.generation += 1;
        store.set_work_error(&row.session, None)?;
        store.touch_workspace(&row.workspace, wot_core::memory::now_ms())?;
        self.work_changed();
        let (daemon, agent, generation) = (self.clone(), agent.clone(), state.generation);
        tokio::spawn(async move {
            daemon
                .work_deliver(agent, generation, wanted, text, attachments)
                .await;
        });
        Ok(())
    }

    /// Open the CLI if needed and hand it the turn's message, once.
    async fn work_deliver(
        self: Arc<Self>,
        agent: Arc<Agent>,
        generation: u64,
        options: AgentOptions,
        text: String,
        attachments: Vec<Attachment>,
    ) {
        let mut conn = agent.conn.lock().await;
        let mut fresh = false;
        loop {
            if self.shutdown.is_cancelled() {
                return;
            }
            if let Err(e) = self.work_open(&agent, &mut conn, &options).await {
                self.work_end(&agent, Some(generation), End::Failed(e.to_string()));
                return;
            }
            let Some(cli) = conn.as_ref().map(|c| c.cli.clone()) else {
                return;
            };
            {
                let mut state = agent.state();
                if state.generation != generation || state.log.turn.is_none() {
                    return;
                }
                if state.cancel {
                    drop(state);
                    self.work_end(&agent, Some(generation), End::Interrupted);
                    return;
                }
                state.sent = true;
            }
            match cli.send(&text, &attachments, Delivery::Turn).await {
                Ok(()) => return,
                // The CLI only now noticed the conversation is gone: start over, once.
                Err(WorkError::ResumeLost) if !fresh => {
                    fresh = true;
                    self.work_forget_conversation(&agent);
                    self.work_close_conn(&agent, &mut conn).await;
                }
                Err(e) => {
                    self.work_end(&agent, Some(generation), End::Failed(e.to_string()));
                    return;
                }
            }
        }
    }

    fn work_forget_conversation(&self, agent: &Agent) {
        let _ = self
            .journal
            .store()
            .set_work_native_id(&agent.session, None);
        let mut state = agent.state();
        state.sent = false;
        state.log.content(
            self,
            AgentEvent::Text(
                "_The earlier conversation no longer exists in the CLI, so this one starts fresh._"
                    .into(),
            ),
        );
        state.log.end_message(self);
    }

    /// Make `conn` a live CLI session with these options.
    async fn work_open(
        self: &Arc<Self>,
        agent: &Arc<Agent>,
        conn: &mut Option<Conn>,
        options: &AgentOptions,
    ) -> Result<(), WorkError> {
        if let Some(open) = conn.as_mut() {
            let dead = {
                let state = agent.state();
                state.dead || state.epoch != open.epoch
            };
            if !dead {
                if open.options == *options {
                    return Ok(());
                }
                match open.cli.configure(options).await {
                    Ok(()) => {
                        open.options = options.clone();
                        return Ok(());
                    }
                    Err(WorkError::Unsupported(_)) => {}
                    Err(e) => return Err(e),
                }
            }
            self.work_close_conn(agent, conn).await;
        }
        let failed = WorkError::Failed;
        let store = self.journal.store();
        let row = self
            .work_agent_row(&agent.session)
            .map_err(|e| failed(e.message))?;
        let cwd = store
            .workspace(&row.workspace)
            .map_err(|e| failed(e.to_string()))?
            .map(|w| PathBuf::from(w.path))
            .filter(|p| p.is_dir())
            .ok_or_else(|| failed("the workspace folder no longer exists".into()))?;
        let drivers = self.work_drivers();
        let adapter = drivers
            .adapter(&row.provider)
            .ok_or_else(|| failed(format!("{} cannot run as a coding agent", row.provider)))?;
        let command = drivers
            .command(&row.provider, &(self.settings)())
            .map_err(failed)?;
        let instructions = self.work_instructions(&row);
        let mut resume = row.native_id;
        let (cli, events, epoch) = loop {
            let epoch = {
                let mut state = agent.state();
                state.epoch += 1;
                state.dead = false;
                state.epoch
            };
            let spec = OpenSpec {
                command: command.clone(),
                cwd: cwd.clone(),
                options: options.clone(),
                resume: resume.clone(),
                instructions: instructions.clone(),
                mcp: self.work_mcp(&agent.session),
            };
            match adapter.open(spec).await {
                Ok((cli, events)) => break (cli, events, epoch),
                Err(WorkError::ResumeLost) if resume.is_some() => {
                    resume = None;
                    self.work_forget_conversation(agent);
                }
                Err(e) => {
                    self.work.tokens.revoke(&agent.session);
                    return Err(e);
                }
            }
        };
        tokio::spawn(self.clone().work_pump(agent.clone(), epoch, events));
        *conn = Some(Conn {
            cli,
            options: options.clone(),
            epoch,
        });
        Ok(())
    }

    /// What is added to the CLI's own system prompt. Stable for the agent's whole life.
    fn work_instructions(&self, row: &AgentRow) -> String {
        let store = self.journal.store();
        let Some(workspace) = store.workspace(&row.workspace).ok().flatten() else {
            return INSTRUCTIONS.into();
        };
        let Some(project) = store.project(&workspace.project).ok().flatten() else {
            return INSTRUCTIONS.into();
        };
        let (mut depth, mut above) = (1u32, row.parent.clone());
        while let Some(p) = above.filter(|_| depth < 16) {
            let Ok(Some(a)) = store.work_agent(&p) else {
                break;
            };
            depth += 1;
            above = a.parent;
        }
        let parent_agent = row
            .parent
            .as_ref()
            .and_then(|p| store.work_agent(p).ok().flatten());
        let parent_bot = row.parent.as_ref().and_then(|p| {
            if parent_agent.is_some() {
                None
            } else {
                store.session_info(p).ok().map(|(b, _)| b)
            }
        });
        let starter = if row.parent.is_none() {
            Starter::User
        } else if let Some(a) = &parent_agent {
            Starter::Agent(&a.title)
        } else if let Some(b) = &parent_bot {
            Starter::Wot(&b.0)
        } else {
            Starter::User
        };
        tools::agent_instructions(&project, &workspace, starter, depth)
    }

    /// The MCP server that gives an agent its wot tools, with a token of its own.
    fn work_mcp(&self, session: &SessionId) -> Option<McpCommand> {
        let command = self.work_drivers().wot_binary()?;
        let token = self.work.tokens.issue(session);
        let socket = self
            .work
            .socket
            .get()
            .cloned()
            .unwrap_or_else(wot_core::paths::socket_path);
        Some(McpCommand {
            name: "wot".into(),
            command,
            args: vec!["work-mcp".into()],
            env: vec![
                ("WOT_WORK_TOKEN".into(), token),
                ("WOT_SOCKET".into(), socket.to_string_lossy().into_owned()),
            ],
        })
    }

    async fn work_close_conn(&self, agent: &Agent, conn: &mut Option<Conn>) {
        let Some(open) = conn.take() else { return };
        {
            let mut state = agent.state();
            // Whatever the old process still says is not heard.
            if state.epoch == open.epoch {
                state.epoch += 1;
            }
        }
        self.work.tokens.revoke(&agent.session);
        open.cli.close().await;
    }

    async fn work_pump(
        self: Arc<Self>,
        agent: Arc<Agent>,
        epoch: u64,
        mut events: mpsc::Receiver<AgentEvent>,
    ) {
        let mut flush_at: Option<Instant> = None;
        loop {
            let event = tokio::select! {
                e = events.recv() => e,
                () = tokio::time::sleep_until(flush_at.unwrap_or_else(Instant::now)),
                    if flush_at.is_some() =>
                {
                    flush_at = None;
                    let mut state = agent.state();
                    if !state.closed {
                        state.log.flush(&self, false);
                        for child in state.children.values_mut() {
                            child.flush(&self, false);
                        }
                    }
                    continue;
                }
            };
            let last = event.is_none();
            let event = event.unwrap_or_else(|| AgentEvent::Exited("the CLI stopped".into()));
            let buffered = self.work_event(&agent, epoch, event);
            flush_at = match buffered {
                true => flush_at.or_else(|| Some(Instant::now() + FLUSH_AFTER)),
                false => None,
            };
            if last {
                return;
            }
        }
    }

    /// Apply one event. Returns whether text is waiting to be written.
    fn work_event(self: &Arc<Self>, agent: &Arc<Agent>, epoch: u64, event: AgentEvent) -> bool {
        let mut state = agent.state();
        if state.closed || state.epoch != epoch || self.shutdown.is_cancelled() {
            return false;
        }
        let live = state.log.turn.is_some() && state.sent;
        let end = match event {
            AgentEvent::NativeId(id) => {
                let _ = self
                    .journal
                    .store()
                    .set_work_native_id(&agent.session, Some(&id));
                None
            }
            e @ (AgentEvent::Usage(_) | AgentEvent::Todos(_)) => {
                state.log.content(self, e);
                None
            }
            AgentEvent::Exited(reason) => {
                state.dead = true;
                self.work.tokens.revoke(&agent.session);
                Some(End::Failed(reason))
            }
            _ if !live => None,
            e @ (AgentEvent::Text(_)
            | AgentEvent::TextDone
            | AgentEvent::ToolStarted { .. }
            | AgentEvent::ToolFinished { .. }) => {
                state.log.content(self, e);
                None
            }
            AgentEvent::Permission {
                id,
                call,
                tool,
                summary,
                session_approvable,
            } => {
                state.log.end_message(self);
                let approval = ApprovalId::new();
                state.approvals.insert(approval.clone(), id);
                let call = call
                    .and_then(|c| state.log.calls.get(&c).map(|(id, _)| id.clone()))
                    .unwrap_or_default();
                let pending = PendingApproval {
                    id: approval,
                    turn: state.log.id(),
                    call,
                    tool,
                    summary: self.work_scrub(&summary),
                    session_approvable,
                    session_pattern: None,
                };
                state
                    .log
                    .append(self, SessionEvent::ApprovalRequested { approval: pending });
                self.work_changed();
                None
            }
            AgentEvent::Question(question) => {
                state.log.end_message(self);
                state.questions.insert(question.id.clone());
                let question: WorkQuestion = serde_json::to_value(&question)
                    .ok()
                    .and_then(|v| serde_json::from_value(self.work_scrub_json(v)).ok())
                    .unwrap_or(question);
                state
                    .log
                    .append(self, SessionEvent::QuestionRequested { question });
                self.work_changed();
                None
            }
            AgentEvent::Withdrawn { id } => {
                let approval = state
                    .approvals
                    .iter()
                    .find(|(_, native)| **native == id)
                    .map(|(a, _)| a.clone());
                if let Some(approval) = approval {
                    state.approvals.remove(&approval);
                    state.log.append(
                        self,
                        SessionEvent::ApprovalResolved {
                            approval,
                            approved: false,
                        },
                    );
                } else if state.questions.remove(&id) {
                    state
                        .log
                        .append(self, SessionEvent::QuestionResolved { id, answers: None });
                }
                self.work_changed();
                None
            }
            AgentEvent::Child {
                child,
                parent,
                title,
                event,
            } => {
                self.work_child(&mut state, &agent.session, child, parent, title, *event);
                None
            }
            AgentEvent::TurnCompleted => Some(End::Completed),
            AgentEvent::TurnInterrupted => Some(End::Interrupted),
            AgentEvent::TurnFailed(m) => Some(End::Failed(m)),
        };
        let buffered =
            !state.log.text.is_empty() || state.children.values().any(|c| !c.text.is_empty());
        drop(state);
        match end {
            Some(end) => {
                self.work_end(agent, None, end);
                false
            }
            None => buffered,
        }
    }

    /// Something the CLI's own sub-agent did, logged into a read-only session of its own.
    fn work_child(
        &self,
        state: &mut State,
        session: &SessionId,
        child: String,
        parent: Option<String>,
        title: String,
        event: AgentEvent,
    ) {
        if !state.children.contains_key(&child) {
            let store = self.journal.store();
            let Ok(row) = self.work_agent_row(session) else {
                return;
            };
            let parent = parent
                .and_then(|p| state.children.get(&p).map(|c| c.session.clone()))
                .unwrap_or_else(|| session.clone());
            let title = self.work_scrub(&title);
            let made = store
                .workspace(&row.workspace)
                .ok()
                .flatten()
                .and_then(|w| {
                    let bot = BotId(self.default_bot());
                    let id = store.create_work_session(&bot, &w.path, &title).ok()?;
                    let child = AgentRow {
                        session: id.clone(),
                        model: None,
                        effort: None,
                        parent: Some(parent),
                        native: true,
                        ..row
                    };
                    store.add_work_agent(&child).ok()?;
                    Some(id)
                });
            let Some(id) = made else { return };
            let mut log = Log::new(id);
            log.begin(TurnId::new());
            log.append(
                self,
                SessionEvent::UserMessage {
                    turn: log.id(),
                    text: title,
                    attachments: Vec::new(),
                },
            );
            state.children.insert(child.clone(), log);
            self.work_changed();
        }
        let Some(log) = state.children.get_mut(&child) else {
            return;
        };
        if log.turn.is_none() {
            return;
        }
        let end = match event {
            AgentEvent::TurnCompleted => End::Completed,
            AgentEvent::TurnInterrupted => End::Interrupted,
            AgentEvent::TurnFailed(m) | AgentEvent::Exited(m) => End::Failed(m),
            other => return log.content(self, other),
        };
        log.finish(self, &end);
        self.work_changed();
    }

    /// End the running turn: close its cards and sub-agents, record the report, then go on.
    /// With `generation`, only if that turn is still the current one.
    fn work_end(self: &Arc<Self>, agent: &Arc<Agent>, generation: Option<u64>, end: End) {
        let generation = {
            let mut state = agent.state();
            // At shutdown turns stay open: recovery reports them at the next start.
            if state.closed
                || self.shutdown.is_cancelled()
                || state.log.turn.is_none()
                || generation.is_some_and(|g| g != state.generation)
            {
                return;
            }
            self.work_finish(&agent.session, &mut state, &end);
            state.generation
        };
        self.work_deliver_reports();
        if end != End::Interrupted {
            self.work_drain(&agent.session, None);
        }
        self.work_idle(agent.clone(), generation);
    }

    fn work_finish(&self, session: &SessionId, state: &mut State, end: &End) {
        for (approval, _) in std::mem::take(&mut state.approvals) {
            state.log.append(
                self,
                SessionEvent::ApprovalResolved {
                    approval,
                    approved: false,
                },
            );
        }
        for id in std::mem::take(&mut state.questions) {
            state
                .log
                .append(self, SessionEvent::QuestionResolved { id, answers: None });
        }
        let child_end = match end {
            End::Completed => End::Completed,
            _ => End::Interrupted,
        };
        for child in state.children.values_mut() {
            if child.turn.is_some() {
                child.finish(self, &child_end);
            }
        }
        state.log.end_message(self);
        let store = self.journal.store();
        let row = self.work_agent_row(session).ok();
        // Saved before the turn is logged as over, so a crash cannot lose the report.
        if let Some(r) = row
            .as_ref()
            .and_then(|row| report(store, row, &state.log.id(), end))
        {
            let _ = store.add_work_report(&r);
        }
        let error = match end {
            End::Failed(m) => Some(self.work_scrub(m)),
            _ => None,
        };
        let _ = store.set_work_error(session, error.as_deref());
        state.log.finish(self, end);
        if let Some(row) = row {
            let _ = store.touch_workspace(&row.workspace, wot_core::memory::now_ms());
        }
        self.work_changed();
    }

    /// Start the oldest queued message (or `first`) of an idle agent.
    pub(crate) fn work_drain(self: &Arc<Self>, session: &SessionId, first: Option<&str>) {
        if self.shutdown.is_cancelled() {
            return;
        }
        let Ok(row) = self.work_talkable(session) else {
            return;
        };
        let agent = self.agent_handle(session);
        let mut state = agent.state();
        if state.closed || state.log.turn.is_some() {
            return;
        }
        let store = self.journal.store();
        let Ok(queue) = store.queued_messages(session) else {
            return;
        };
        let mut waiting = queue
            .into_iter()
            .filter(|q| first.is_none_or(|id| q.id == id) && !state.steering.contains(&q.id));
        let next = loop {
            let Some(next) = waiting.next() else { return };
            if !store.has_idempotency_key(session, &next.id).unwrap_or(true) {
                break next;
            }
            // Already in the log (a crash between the two appends): never send it twice.
            state.log.append(
                self,
                SessionEvent::MessageDequeued {
                    id: next.id,
                    sent: true,
                },
            );
        };
        drop(waiting);
        let options = self
            .queue_options
            .lock()
            .expect("queue options poisoned")
            .remove(&(session.clone(), next.id.clone()))
            .unwrap_or_default();
        let id = next.id.clone();
        if let Err(e) = self.work_start_turn(
            &agent,
            &mut state,
            row,
            next.text,
            next.id,
            options,
            next.attachments,
        ) {
            tracing::warn!(%session, error = %e.message, "queued message stays queued");
            return;
        }
        state
            .log
            .append(self, SessionEvent::MessageDequeued { id, sent: true });
    }

    /// Push a queued message into the running turn. It stays queued if the CLI cannot.
    pub(crate) fn work_steer(self: &Arc<Self>, session: &SessionId, id: String) {
        let agent = self.agent_handle(session);
        {
            let mut state = agent.state();
            if state.log.turn.is_none() {
                drop(state);
                return self.work_drain(session, Some(&id));
            }
            if !state.steering.insert(id.clone()) {
                return;
            }
        }
        let daemon = self.clone();
        tokio::spawn(async move {
            let conn = agent.conn.lock().await;
            let message = daemon
                .journal
                .store()
                .queued_messages(&agent.session)
                .ok()
                .and_then(|q| q.into_iter().find(|m| m.id == id));
            let cli = conn.as_ref().map(|c| c.cli.clone());
            let running = {
                let state = agent.state();
                state.log.turn.is_some() && state.sent
            };
            let sent = match (&message, cli) {
                (Some(m), Some(cli)) if running => cli
                    .send(&m.text, &m.attachments, Delivery::Steer)
                    .await
                    .is_ok(),
                _ => false,
            };
            drop(conn);
            let idle = {
                let mut state = agent.state();
                state.steering.remove(&id);
                if sent
                    && !state.closed
                    && let Some(m) = message
                {
                    daemon.work_steered(&mut state, m.id, m.text, m.attachments);
                }
                state.log.turn.is_none()
            };
            // The turn ended while we tried; the drain then passed this message over.
            if idle && !sent {
                daemon.work_drain(&agent.session, None);
            }
        });
    }

    /// The CLI took a steered message: it now opens the part of the turn that answers it.
    fn work_steered(
        &self,
        state: &mut State,
        id: String,
        text: String,
        attachments: Vec<Attachment>,
    ) {
        let running = state.log.turn.is_some();
        state.log.end_message(self);
        let turn = TurnId::new();
        let _ = self.journal.append(
            &state.log.session,
            &SessionEvent::UserMessage {
                turn: turn.clone(),
                text,
                attachments,
            },
            Some(&id),
        );
        state.log.begin(turn);
        state
            .log
            .append(self, SessionEvent::MessageDequeued { id, sent: true });
        if !running {
            state.log.finish(self, &End::Completed);
        }
    }

    /// `Op::Cancel`: stop the running turn; the conversation goes on.
    pub(crate) fn work_cancel(self: &Arc<Self>, session: &SessionId) -> Result<(), OpError> {
        let agent = self.agent_handle(session);
        let generation = {
            let mut state = agent.state();
            if state.log.turn.is_none() {
                return Err(OpError::new(
                    ErrorCode::NotFound,
                    "no running turn in that session",
                ));
            }
            state.cancel = true;
            // Not sent yet: the delivery sees the flag and never sends.
            if !state.sent {
                return Ok(());
            }
            state.generation
        };
        let daemon = self.clone();
        tokio::spawn(async move {
            let cli = agent.conn.lock().await.as_ref().map(|c| c.cli.clone());
            let running = |agent: &Agent| {
                let state = agent.state();
                state.generation == generation && state.log.turn.is_some()
            };
            if let Some(cli) = cli
                && running(&agent)
                && cli.interrupt().await.is_ok()
            {
                tokio::time::sleep(INTERRUPT_GRACE).await;
            }
            // It would not stop: stop the process.
            if running(&agent) {
                let mut conn = agent.conn.lock().await;
                daemon.work_close_conn(&agent, &mut conn).await;
                drop(conn);
                daemon.work_end(&agent, Some(generation), End::Interrupted);
            }
        });
        Ok(())
    }

    /// `Op::Approve` for a coding agent's card. False when no agent waits on it.
    pub(crate) fn work_approve(
        self: &Arc<Self>,
        approval: &ApprovalId,
        decision: ApprovalDecision,
    ) -> bool {
        for agent in self.live_agents() {
            let native = {
                let mut state = agent.state();
                let Some(native) = state.approvals.remove(approval) else {
                    continue;
                };
                state.log.append(
                    self,
                    SessionEvent::ApprovalResolved {
                        approval: approval.clone(),
                        approved: decision != ApprovalDecision::Deny,
                    },
                );
                native
            };
            self.work_changed();
            let daemon = self.clone();
            tokio::spawn(async move {
                let cli = agent.conn.lock().await.as_ref().map(|c| c.cli.clone());
                if let Some(cli) = cli
                    && let Err(e) = cli.answer_permission(&native, decision).await
                {
                    daemon.work_answer_failed(&agent, e).await;
                }
            });
            return true;
        }
        false
    }

    /// `Op::AnswerQuestion`.
    pub(crate) fn work_answer(
        self: &Arc<Self>,
        session: &SessionId,
        question: String,
        answers: Option<Vec<Vec<String>>>,
    ) -> Result<(), OpError> {
        self.work_agent_row(session)?;
        let agent = self.agent_handle(session);
        {
            let mut state = agent.state();
            if !state.questions.remove(&question) {
                return Err(OpError::new(
                    ErrorCode::NotFound,
                    "that question is no longer open",
                ));
            }
            state.log.append(
                self,
                SessionEvent::QuestionResolved {
                    id: question.clone(),
                    answers: answers.clone(),
                },
            );
        }
        self.work_changed();
        let daemon = self.clone();
        tokio::spawn(async move {
            let cli = agent.conn.lock().await.as_ref().map(|c| c.cli.clone());
            if let Some(cli) = cli
                && let Err(e) = cli.answer_question(&question, answers).await
            {
                daemon.work_answer_failed(&agent, e).await;
            }
        });
        Ok(())
    }

    /// The CLI would wait for ever on an answer it did not get.
    async fn work_answer_failed(self: &Arc<Self>, agent: &Arc<Agent>, error: WorkError) {
        let mut conn = agent.conn.lock().await;
        self.work_close_conn(agent, &mut conn).await;
        drop(conn);
        self.work_end(
            agent,
            None,
            End::Failed(format!("could not answer the agent: {error}")),
        );
    }

    /// Close the process after it has been idle; the next message reopens it with `resume`.
    fn work_idle(self: &Arc<Self>, agent: Arc<Agent>, generation: u64) {
        let daemon = self.clone();
        let after = self.work_drivers().idle();
        tokio::spawn(async move {
            tokio::select! {
                () = daemon.shutdown.cancelled() => return,
                () = tokio::time::sleep(after) => {}
            }
            let mut conn = agent.conn.lock().await;
            let idle = {
                let state = agent.state();
                state.generation == generation && state.log.turn.is_none()
            };
            if idle {
                daemon.work_close_conn(&agent, &mut conn).await;
            }
        });
    }

    /// Stop an agent's turn and process to archive it. It takes no messages until
    /// [`Self::work_forget_agent`].
    pub(crate) async fn work_stop_agent(self: &Arc<Self>, session: &SessionId) {
        let agent = self.agent_handle(session);
        {
            let mut state = agent.state();
            if state.log.turn.is_some() {
                self.work_finish(session, &mut state, &End::Interrupted);
            }
            state.closed = true;
        }
        let mut conn = agent.conn.lock().await;
        self.work_close_conn(&agent, &mut conn).await;
        drop(conn);
        self.work_deliver_reports();
    }

    pub(crate) fn work_forget_agent(&self, session: &SessionId) {
        self.work
            .live
            .lock()
            .expect("live agents poisoned")
            .remove(session);
    }

    /// Forget every agent without writing anything (wipe), closing the processes behind.
    pub(crate) fn work_drop_agents(self: &Arc<Self>) {
        let agents: Vec<Arc<Agent>> = self
            .work
            .live
            .lock()
            .expect("live agents poisoned")
            .drain()
            .map(|(_, a)| a)
            .collect();
        self.work.tokens.clear();
        for agent in agents {
            agent.state().closed = true;
            let daemon = self.clone();
            if let Ok(rt) = tokio::runtime::Handle::try_current() {
                rt.spawn(async move {
                    let mut conn = agent.conn.lock().await;
                    daemon.work_close_conn(&agent, &mut conn).await;
                });
            }
        }
    }

    /// Shutdown: close every CLI process. Turns stay marked running, for recovery to report.
    pub(crate) async fn work_close_all(&self) {
        let closing = self.live_agents().into_iter().map(|agent| async move {
            let mut conn = agent.conn.lock().await;
            self.work_close_conn(&agent, &mut conn).await;
        });
        let all = futures_util::future::join_all(closing);
        if tokio::time::timeout(Duration::from_secs(5), all)
            .await
            .is_err()
        {
            tracing::warn!("a coding agent did not stop in time");
        }
    }

    /// Hand every waiting report to whoever started the agent, once. A report that cannot be
    /// delivered now (not signed in) stays for the next time.
    pub(crate) fn work_deliver_reports(self: &Arc<Self>) {
        if self.shutdown.is_cancelled() {
            return;
        }
        let _one = self.work.reporting.lock().expect("reporting poisoned");
        let store = self.journal.store();
        let Ok(reports) = store.work_reports() else {
            return;
        };
        for report in reports {
            let delivered = self.work_deliver_report(&report).unwrap_or_else(|e| {
                // Refused for good (the parent is gone or takes no messages).
                let gone = matches!(e.code, ErrorCode::NotFound | ErrorCode::BadRequest);
                tracing::debug!(parent = %report.parent, error = %e.message, "report not delivered");
                gone
            });
            if delivered {
                let _ = store.remove_work_report(&report.key);
            }
        }
    }

    fn work_deliver_report(self: &Arc<Self>, report: &Report) -> Result<bool, OpError> {
        let store = self.journal.store();
        let parent = &report.parent;
        store.session_info(parent)?;
        if store.has_idempotency_key(parent, &report.key)?
            || store
                .queued_messages(parent)?
                .iter()
                .any(|q| q.id == report.key)
        {
            return Ok(true);
        }
        let (text, key) = (report.text.clone(), report.key.clone());
        if self.not_ours(parent) {
            self.work_message(
                parent,
                text,
                key,
                TurnOptions::default(),
                Vec::new(),
                false,
                true,
            )?;
        } else {
            self.send_message(parent.clone(), text, key, TurnOptions::default())?;
        }
        Ok(true)
    }
}

impl Agent {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().expect("agent state poisoned")
    }
}
