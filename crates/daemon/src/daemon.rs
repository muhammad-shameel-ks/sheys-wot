//! The daemon's brain: owns the journal, runs turns, resolves per-turn configuration.
//!
//! A fresh `Agent` is built for every turn so that a changed API key, model or effort
//! (`wot login`, `wot models`) applies to the next message without restarting. The
//! things that must outlive a turn (approvals, "approve for session" memory, the log)
//! live here.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use tokio_util::sync::CancellationToken;
use wot_core::agent::{Agent, AgentConfig, AllowList, Approver};
use wot_core::credentials::{self, CredentialStore, OPENCODE_GO, OPENCODE_KEY_ENV};
use wot_core::journal::Journal;
use wot_core::llm::openai::OpenAiCompat;
use wot_core::llm::{Effort, LlmBackend, opencode};
use wot_core::settings::{Settings, SettingsStore};
use wot_core::store::StoreError;
use wot_protocol::{
    ApprovalMode, BotId, BotInfo, EffortChoice, ErrorCode, Op, SessionId, SessionStatus,
    SessionSummary, TurnId, TurnOptions,
};

use crate::approvals::ApprovalHub;

const MAX_MESSAGE_BYTES: usize = 200 * 1024;

/// Supplies the model backend for each turn (so credentials are re-read every time).
pub trait LlmProvider: Send + Sync {
    fn backend(&self) -> Result<Arc<dyn LlmBackend>, String>;
}

/// OpenCode Go with the key from `OPENCODE_API_KEY` or the stored credentials.
pub struct OpenCodeProvider;

impl LlmProvider for OpenCodeProvider {
    fn backend(&self) -> Result<Arc<dyn LlmBackend>, String> {
        let store = CredentialStore::default_location();
        let key = credentials::resolve(&store, OPENCODE_GO, OPENCODE_KEY_ENV)
            .map_err(|e| format!("reading credentials: {e}"))?
            .ok_or_else(|| "not signed in; run `wot login`".to_owned())?;
        Ok(Arc::new(OpenAiCompat::new(opencode::chat_url(), key.key)))
    }
}

/// Always returns the same backend (tests).
pub struct FixedProvider(pub Arc<dyn LlmBackend>);

impl LlmProvider for FixedProvider {
    fn backend(&self) -> Result<Arc<dyn LlmBackend>, String> {
        Ok(self.0.clone())
    }
}

#[derive(Debug)]
pub struct OpError {
    pub code: ErrorCode,
    pub message: String,
}

impl OpError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl From<StoreError> for OpError {
    fn from(e: StoreError) -> Self {
        match e {
            StoreError::NotFound(id) => {
                OpError::new(ErrorCode::NotFound, format!("no such session: {id}"))
            }
            other => OpError::new(ErrorCode::Internal, other.to_string()),
        }
    }
}

pub enum Reply {
    Ack,
    SessionCreated(SessionId),
    Bots(Vec<BotInfo>),
    Sessions(Vec<SessionSummary>),
}

enum Work {
    Send { text: String, key: String },
    Resume,
}

type SettingsFn = Arc<dyn Fn() -> Settings + Send + Sync>;
type WorkspaceFn = Arc<dyn Fn(&str) -> PathBuf + Send + Sync>;

pub struct Daemon {
    journal: Arc<Journal>,
    llm: Arc<dyn LlmProvider>,
    settings: SettingsFn,
    bot_workspace: WorkspaceFn,
    approvals: Arc<ApprovalHub>,
    allow: AllowList,
    running: Mutex<HashMap<SessionId, CancellationToken>>,
    shutdown: CancellationToken,
    bots: Vec<BotId>,
}

impl Daemon {
    pub fn new(
        journal: Arc<Journal>,
        llm: Arc<dyn LlmProvider>,
        settings: impl Fn() -> Settings + Send + Sync + 'static,
        bot_workspace: impl Fn(&str) -> PathBuf + Send + Sync + 'static,
    ) -> Arc<Self> {
        Arc::new(Self {
            journal,
            llm,
            settings: Arc::new(settings),
            bot_workspace: Arc::new(bot_workspace),
            approvals: Arc::new(ApprovalHub::default()),
            allow: AllowList::default(),
            running: Mutex::new(HashMap::new()),
            shutdown: CancellationToken::new(),
            bots: vec![BotId("default".into())],
        })
    }

    /// Production wiring: OpenCode Go, settings from disk, bot workspaces under the data dir.
    pub fn with_defaults(journal: Arc<Journal>) -> Arc<Self> {
        Self::new(
            journal,
            Arc::new(OpenCodeProvider),
            || SettingsStore::default_location().load().unwrap_or_default(),
            wot_core::paths::bot_workspace,
        )
    }

    pub fn journal(&self) -> &Arc<Journal> {
        &self.journal
    }

    pub fn shutdown_token(&self) -> CancellationToken {
        self.shutdown.clone()
    }

    /// Stop accepting work and cancel every running turn.
    pub fn shutdown(&self) {
        self.shutdown.cancel();
    }

    pub fn running_turns(&self) -> usize {
        self.running.lock().expect("running map poisoned").len()
    }

    fn bots_info(&self) -> Vec<BotInfo> {
        let model = (self.settings)().model_or_fallback();
        self.bots
            .iter()
            .map(|id| BotInfo {
                id: id.clone(),
                model_role_default: model.clone(),
            })
            .collect()
    }

    /// Everything except `Hello` / `Subscribe` / `Unsubscribe`, which need connection state.
    pub fn handle(self: &Arc<Self>, op: Op) -> Result<Reply, OpError> {
        match op {
            Op::ListBots => Ok(Reply::Bots(self.bots_info())),
            Op::ListSessions => Ok(Reply::Sessions(self.journal.store().list_sessions()?)),
            Op::CreateSession { bot, workspace } => self.create_session(bot, workspace),
            Op::SendMessage {
                session,
                text,
                idempotency_key,
                options,
            } => self.send_message(session, text, idempotency_key, options),
            Op::Approve { approval, decision } => {
                self.approvals.resolve(&approval, decision);
                Ok(Reply::Ack)
            }
            Op::Cancel { session } => {
                match self
                    .running
                    .lock()
                    .expect("running map poisoned")
                    .get(&session)
                {
                    Some(token) => {
                        token.cancel();
                        Ok(Reply::Ack)
                    }
                    None => Err(OpError::new(
                        ErrorCode::NotFound,
                        "no running turn in that session",
                    )),
                }
            }
            Op::Resume { session } => self.resume(session),
            Op::Hello { .. } | Op::Subscribe { .. } | Op::Unsubscribe { .. } => {
                Err(OpError::new(ErrorCode::BadRequest, "not valid here"))
            }
        }
    }

    fn create_session(&self, bot: BotId, workspace: Option<String>) -> Result<Reply, OpError> {
        if !self.bots.contains(&bot) {
            return Err(OpError::new(
                ErrorCode::NotFound,
                format!("no such bot: {bot}"),
            ));
        }
        let dir = match workspace {
            Some(p) => std::fs::canonicalize(&p)
                .ok()
                .filter(|d| d.is_dir())
                .ok_or_else(|| {
                    OpError::new(
                        ErrorCode::BadRequest,
                        format!("workspace is not a directory: {p}"),
                    )
                })?,
            None => {
                let dir = (self.bot_workspace)(&bot.0);
                std::fs::create_dir_all(&dir).map_err(|e| {
                    OpError::new(
                        ErrorCode::Internal,
                        format!("creating {}: {e}", dir.display()),
                    )
                })?;
                dir
            }
        };
        let id = self
            .journal
            .store()
            .create_session(&bot, Some(&dir.to_string_lossy()))?;
        Ok(Reply::SessionCreated(id))
    }

    /// Resolve model / effort / workspace for one turn from options, then saved settings.
    fn turn_config(
        &self,
        session: &SessionId,
        options: &TurnOptions,
    ) -> Result<AgentConfig, OpError> {
        let settings = (self.settings)();
        let (bot, workspace) = self.journal.store().session_info(session)?;
        let workspace = workspace
            .map(PathBuf::from)
            .unwrap_or_else(|| (self.bot_workspace)(&bot.0));
        if !workspace.is_dir() {
            return Err(OpError::new(
                ErrorCode::BadRequest,
                format!(
                    "the session's workspace no longer exists: {}",
                    workspace.display()
                ),
            ));
        }
        let models = if options.models.is_empty() {
            vec![settings.model_or_fallback()]
        } else {
            options.models.clone()
        };
        let mut cfg = AgentConfig::new(models, workspace);
        cfg.effort = match options.effort {
            Some(EffortChoice::Auto) => None,
            Some(EffortChoice::Low) => Some(Effort::Low),
            Some(EffortChoice::Medium) => Some(Effort::Medium),
            Some(EffortChoice::High) => Some(Effort::High),
            None => settings.default_effort,
        };
        cfg.approval = options
            .mode
            .or(settings.default_mode)
            .unwrap_or(ApprovalMode::Ask);
        if let Some(n) = options.max_steps {
            cfg.max_steps = n.clamp(1, 200);
        }
        Ok(cfg)
    }

    fn send_message(
        self: &Arc<Self>,
        session: SessionId,
        text: String,
        key: String,
        options: TurnOptions,
    ) -> Result<Reply, OpError> {
        self.journal.store().session_info(&session)?; // NotFound early
        if text.trim().is_empty() {
            return Err(OpError::new(ErrorCode::BadRequest, "the message is empty"));
        }
        if text.len() > MAX_MESSAGE_BYTES {
            return Err(OpError::new(
                ErrorCode::BadRequest,
                "the message is too large",
            ));
        }
        if key.is_empty() {
            return Err(OpError::new(
                ErrorCode::BadRequest,
                "idempotency_key is required",
            ));
        }
        let backend = self
            .llm
            .backend()
            .map_err(|m| OpError::new(ErrorCode::Unauthorized, m))?;
        let cfg = self.turn_config(&session, &options)?;
        self.spawn_turn(session, Work::Send { text, key }, backend, cfg)?;
        Ok(Reply::Ack)
    }

    fn resume(self: &Arc<Self>, session: SessionId) -> Result<Reply, OpError> {
        let (snapshot, _) = self.journal.store().snapshot(&session)?;
        if snapshot.status != SessionStatus::Paused {
            return Err(OpError::new(
                ErrorCode::BadRequest,
                "the session is not paused",
            ));
        }
        let backend = self
            .llm
            .backend()
            .map_err(|m| OpError::new(ErrorCode::Unauthorized, m))?;
        let cfg = self.turn_config(&session, &TurnOptions::default())?;
        self.spawn_turn(session, Work::Resume, backend, cfg)?;
        Ok(Reply::Ack)
    }

    fn spawn_turn(
        self: &Arc<Self>,
        session: SessionId,
        work: Work,
        backend: Arc<dyn LlmBackend>,
        cfg: AgentConfig,
    ) -> Result<(), OpError> {
        // Claim the session's single turn slot atomically.
        let token = {
            let mut running = self.running.lock().expect("running map poisoned");
            if running.contains_key(&session) {
                return Err(OpError::new(
                    ErrorCode::Busy,
                    "a turn is already running in that session",
                ));
            }
            let token = self.shutdown.child_token();
            running.insert(session.clone(), token.clone());
            token
        };

        let me = self.clone();
        tokio::spawn(async move {
            let approver: Arc<dyn Approver> = me.approvals.clone();
            let agent = Agent::new(me.journal.clone(), backend, approver, cfg)
                .with_allow_list(me.allow.clone());
            let result = match &work {
                Work::Send { text, key } => agent.run_turn(&session, text, key, &token).await,
                Work::Resume => agent.resume(&session, &token).await,
            };
            match result {
                Ok(outcome) => tracing::debug!(%session, ?outcome, "turn finished"),
                Err(e) => {
                    tracing::error!(%session, error = %e, "turn aborted by a storage error");
                    let _ = me.journal.append(
                        &session,
                        &wot_protocol::SessionEvent::TurnFailed {
                            turn: TurnId::new(),
                            message: format!("internal error: {e}"),
                        },
                        None,
                    );
                }
            }
            me.running
                .lock()
                .expect("running map poisoned")
                .remove(&session);
        });
        Ok(())
    }
}
