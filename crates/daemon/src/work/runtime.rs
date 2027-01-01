//! Projects, workspaces and coding agents.

mod host;
mod turns;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use futures_util::future::BoxFuture;
use tokio::sync::broadcast;
use wot_core::settings::Settings;
use wot_core::work::git::{self, Checkout, Repo, Worktree};
use wot_core::work::store::AgentRow;
use wot_core::work::{Adapter, adapter};
use wot_protocol::{
    ApprovalMode, BotId, ErrorCode, Op, ProjectInfo, ReqId, ServerMessage, SessionId,
    SessionStatus, TurnId, TurnOptions, WorkAgentInfo, WorkAgentSpec, WorkPlacement, WorkTarget,
    WorkspaceInfo, WorkspaceKind,
};

pub(crate) use turns::{End, report};

use super::{not_built, terminals};
use crate::Daemon;
use crate::daemon::OpError;

const MAX_TITLE_CHARS: usize = 60;
const MAX_MESSAGE_BYTES: usize = 200 * 1024;

/// What Work reaches outside the daemon: the agent CLIs and git. Tests replace it.
pub trait Drivers: Send + Sync {
    fn adapter(&self, provider: &str) -> Option<Arc<dyn Adapter>> {
        adapter(provider)
    }

    /// The provider's executable.
    fn command(&self, provider: &str, settings: &Settings) -> Result<String, String> {
        wot_core::llm::agents::require(provider, settings)
    }

    /// Agents and their models, instead of probing the installed ones.
    fn providers(&self) -> Option<Vec<(String, Vec<String>)>> {
        None
    }

    /// The `wot` executable that serves agents their wot tools.
    fn wot_binary(&self) -> Option<PathBuf> {
        let name = if cfg!(windows) { "wot.exe" } else { "wot" };
        std::env::current_exe()
            .ok()
            .and_then(|p| Some(p.parent()?.join(name)))
            .filter(|p| wot_core::user_path::is_executable(p))
            .or_else(|| wot_core::user_path::find("wot"))
    }

    /// How long an idle CLI process is kept.
    fn idle(&self) -> Duration {
        Duration::from_secs(300)
    }

    fn inspect<'a>(&'a self, path: &'a Path) -> BoxFuture<'a, Result<Option<Repo>, String>> {
        Box::pin(git::inspect(path))
    }

    fn branches<'a>(&'a self, repo: &'a Path) -> BoxFuture<'a, Result<Vec<String>, String>> {
        Box::pin(git::branches(repo))
    }

    fn add_worktree<'a>(
        &'a self,
        project: &'a Path,
        root: &'a Path,
        checkout: Checkout,
    ) -> BoxFuture<'a, Result<Worktree, String>> {
        Box::pin(git::add_worktree(project, root, checkout))
    }

    fn at_risk<'a>(&'a self, path: &'a Path) -> BoxFuture<'a, Vec<String>> {
        Box::pin(git::at_risk(path))
    }

    fn remove_worktree<'a>(
        &'a self,
        path: &'a Path,
        root: &'a Path,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(git::remove_worktree(path, root))
    }
}

struct Installed;

impl Drivers for Installed {}

/// Work's in-memory state, one per daemon.
pub struct Runtime {
    pub(crate) drivers: OnceLock<Arc<dyn Drivers>>,
    /// Where this daemon listens, for the agents' MCP server.
    pub(crate) socket: OnceLock<PathBuf>,
    live: Mutex<HashMap<SessionId, Arc<turns::Agent>>>,
    pub(crate) tokens: host::Tokens,
    /// One start or archive at a time, so a retried start makes one thing.
    structure: tokio::sync::Mutex<()>,
    reporting: Mutex<()>,
    changed: broadcast::Sender<()>,
}

impl Default for Runtime {
    fn default() -> Self {
        Self {
            drivers: OnceLock::new(),
            socket: OnceLock::new(),
            live: Mutex::default(),
            tokens: host::Tokens::default(),
            structure: tokio::sync::Mutex::new(()),
            reporting: Mutex::default(),
            // One slot: a slow client needs to know that something changed, not how often.
            changed: broadcast::channel(1).0,
        }
    }
}

fn bad(message: impl Into<String>) -> OpError {
    OpError::new(ErrorCode::BadRequest, message)
}

fn missing(what: &str) -> OpError {
    OpError::new(ErrorCode::NotFound, format!("no such {what}"))
}

/// A title: the first line that says something and does not look like a secret.
fn title_from(text: &str) -> Option<String> {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty())?;
    if wot_core::memory::looks_secret(line) {
        return None;
    }
    let mut title: String = line
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_TITLE_CHARS)
        .collect();
    if line.chars().count() > MAX_TITLE_CHARS {
        title.push('…');
    }
    Some(title)
}

/// A branch or commit name from a client: never something git would read as an option.
fn rev(name: &str) -> Result<String, OpError> {
    if name.is_empty() || name.starts_with('-') || name.chars().any(|c| c.is_control() || c == ' ')
    {
        return Err(bad(format!("not a branch or commit name: {name:?}")));
    }
    Ok(name.to_owned())
}

/// `Op::StartWork`, from a client or from [`wot_core::work::tools::WorkHost`].
pub(crate) struct Start {
    pub project: String,
    pub placement: WorkPlacement,
    pub title: Option<String>,
    pub agent: Option<WorkAgentSpec>,
    pub key: String,
    /// The chat or agent that asks.
    pub parent: Option<SessionId>,
}

impl Daemon {
    /// Replace the agent CLIs and git (tests).
    pub fn set_work_drivers(&self, drivers: Arc<dyn Drivers>) {
        let _ = self.work.drivers.set(drivers);
    }

    /// The socket agents' MCP servers connect back to.
    pub fn set_socket_path(&self, path: PathBuf) {
        let _ = self.work.socket.set(path);
    }

    pub(crate) fn work_drivers(&self) -> Arc<dyn Drivers> {
        self.work
            .drivers
            .get_or_init(|| Arc::new(Installed))
            .clone()
    }

    /// Something `Op::ListWork` lists changed.
    pub(crate) fn work_changed(&self) {
        let _ = self.work.changed.send(());
    }

    pub(crate) fn subscribe_work(&self) -> broadcast::Receiver<()> {
        self.work.changed.subscribe()
    }

    fn worktrees_dir(&self) -> PathBuf {
        self.data_sibling("worktrees")
    }

    /// Attachments of a coding agent's messages: kept out of the user's project.
    pub(crate) fn work_attachments_dir(&self, session: &SessionId) -> PathBuf {
        self.data_sibling("work-attachments").join(&session.0)
    }

    fn work_list(&self, req_id: ReqId) -> Result<ServerMessage, OpError> {
        let store = self.journal.store();
        Ok(ServerMessage::Work {
            req_id,
            projects: store.projects()?,
            workspaces: store.workspaces()?,
            agents: store.work_agents()?.iter().map(AgentRow::info).collect(),
            terminals: terminals::list(self),
        })
    }

    async fn add_project(self: &Arc<Self>, path: &str) -> Result<ProjectInfo, OpError> {
        let given = Path::new(path);
        let dir = given
            .is_absolute()
            .then(|| given.canonicalize().ok().map(wot_core::paths::plain))
            .flatten()
            .filter(|d| d.is_dir())
            .ok_or_else(|| bad(format!("not a folder: {path}")))?;
        if self.holds_wot_data(&dir) {
            return Err(bad("that folder belongs to wot itself"));
        }
        let text = dir
            .to_str()
            .ok_or_else(|| bad("the folder's name is not valid UTF-8"))?
            .to_owned();
        let store = self.journal.store();
        if let Some(p) = store.projects()?.into_iter().find(|p| p.path == text) {
            return Ok(p);
        }
        let repo = self.work_drivers().inspect(&dir).await.unwrap_or_else(|e| {
            tracing::warn!(dir = %dir.display(), error = %e, "could not look for git");
            None
        });
        let project = ProjectInfo {
            id: TurnId::new().0,
            name: dir
                .file_name()
                .map_or_else(|| text.clone(), |n| n.to_string_lossy().into_owned()),
            path: text.clone(),
            is_git: repo.is_some(),
            default_base: repo.and_then(|r| r.default_base),
            created_at_ms: wot_core::memory::now_ms(),
        };
        store.add_project(&project)?;
        self.work_changed();
        Ok(store
            .projects()?
            .into_iter()
            .find(|p| p.path == text)
            .unwrap_or(project))
    }

    fn remove_project(&self, id: &str) -> Result<(), OpError> {
        let store = self.journal.store();
        store.project(id)?.ok_or_else(|| missing("project"))?;
        if store.workspaces()?.iter().any(|w| w.project == id) {
            return Err(bad("archive the project's workspaces first"));
        }
        store.remove_project(id)?;
        self.work_changed();
        Ok(())
    }

    /// The agent CLI is there and the message can be sent, checked before anything is made.
    fn check_agent(&self, spec: &WorkAgentSpec) -> Result<(), OpError> {
        let drivers = self.work_drivers();
        if drivers.adapter(&spec.provider).is_none() {
            return Err(bad(format!(
                "{} cannot run as a coding agent",
                spec.provider
            )));
        }
        drivers
            .command(&spec.provider, &(self.settings)())
            .map_err(bad)?;
        if spec.text.trim().is_empty() && spec.attachments.is_empty() {
            return Err(bad("the message is empty"));
        }
        if spec.text.len() > MAX_MESSAGE_BYTES {
            return Err(bad("the message is too large"));
        }
        Ok(())
    }

    /// The workspace a placement names, and whether it was made just now.
    async fn place(
        &self,
        project: &ProjectInfo,
        placement: WorkPlacement,
        title: Option<String>,
        created_by: Option<SessionId>,
    ) -> Result<(WorkspaceInfo, bool), OpError> {
        let store = self.journal.store();
        let existing = store.workspaces()?;
        let in_project = |w: &&WorkspaceInfo| w.project == project.id;
        let folder = Path::new(&project.path);
        let checkout = match placement {
            WorkPlacement::Workspace { id } => {
                let w = existing
                    .iter()
                    .filter(in_project)
                    .find(|w| w.id == id)
                    .ok_or_else(|| missing("workspace in that project"))?;
                return Ok((w.clone(), false));
            }
            WorkPlacement::Local => {
                if let Some(w) = existing
                    .iter()
                    .filter(in_project)
                    .find(|w| w.kind == WorkspaceKind::Local)
                {
                    return Ok((w.clone(), false));
                }
                None
            }
            WorkPlacement::NewWorktree { base, branch } => {
                let base = match base.or_else(|| project.default_base.clone()) {
                    Some(b) => rev(&b)?,
                    None => "HEAD".into(),
                };
                let branch = match branch {
                    Some(b) => rev(&b)?,
                    // The tail of a UUIDv7 is its random part.
                    None => {
                        let id = TurnId::new().0;
                        format!("wot/{}", &id[id.len() - 8..])
                    }
                };
                Some(Checkout::New { branch, base })
            }
            WorkPlacement::ExistingBranch { branch } => Some(Checkout::Existing {
                branch: rev(&branch)?,
            }),
        };
        if !folder.is_dir() {
            return Err(bad(format!("the folder is gone: {}", project.path)));
        }
        let (kind, path, branch, base) = match checkout {
            None => (WorkspaceKind::Local, project.path.clone(), None, None),
            Some(checkout) => {
                if !project.is_git {
                    return Err(bad("a worktree needs a git repository"));
                }
                let root = self.worktrees_dir();
                std::fs::create_dir_all(&root)
                    .map_err(|e| OpError::new(ErrorCode::Internal, e.to_string()))?;
                let made = self
                    .work_drivers()
                    .add_worktree(folder, &root, checkout)
                    .await
                    .map_err(bad)?;
                (
                    WorkspaceKind::Worktree,
                    made.path.to_string_lossy().into_owned(),
                    Some(made.branch),
                    Some(made.base),
                )
            }
        };
        let now = wot_core::memory::now_ms();
        let workspace = WorkspaceInfo {
            id: TurnId::new().0,
            project: project.id.clone(),
            title: title
                .or_else(|| branch.clone())
                .unwrap_or_else(|| project.name.clone()),
            kind,
            path,
            branch,
            base,
            created_by,
            created_at_ms: now,
            updated_at_ms: now,
        };
        if let Err(e) = store.add_workspace(&workspace) {
            self.discard_workspace(&workspace).await;
            return Err(e.into());
        }
        Ok((workspace, true))
    }

    /// Undo a workspace this start just made.
    async fn discard_workspace(&self, w: &WorkspaceInfo) {
        if w.kind == WorkspaceKind::Worktree
            && let Err(e) = self
                .work_drivers()
                .remove_worktree(Path::new(&w.path), &self.worktrees_dir())
                .await
        {
            tracing::warn!(path = %w.path, error = %e, "could not remove the new worktree");
        }
        let _ = self.journal.store().remove_workspace(&w.id);
    }

    /// The caller holds `work.structure`.
    async fn start_work(
        self: &Arc<Self>,
        start: Start,
    ) -> Result<(WorkspaceInfo, Option<WorkAgentInfo>), OpError> {
        if start.key.is_empty() {
            return Err(bad("idempotency_key is required"));
        }
        let store = self.journal.store();
        if let Some((workspace, session)) = store.work_start(&start.key)? {
            let workspace = store
                .workspace(&workspace)?
                .ok_or_else(|| bad("that work was archived since"))?;
            let agent = match session {
                Some(s) => store.work_agent(&s)?.map(|a| a.info()),
                None => None,
            };
            return Ok((workspace, agent));
        }
        let project = store
            .project(&start.project)?
            .ok_or_else(|| missing("project"))?;
        if let Some(spec) = &start.agent {
            self.check_agent(spec)?;
        }
        let title = start.title.filter(|t| !t.trim().is_empty()).or_else(|| {
            let spec = start.agent.as_ref()?;
            spec.title.clone().or_else(|| title_from(&spec.text))
        });
        let (workspace, made) = self
            .place(&project, start.placement, title, start.parent.clone())
            .await?;
        let agent = match start.agent {
            None => None,
            Some(spec) => match self
                .start_agent(&workspace, spec, &start.key, start.parent)
                .await
            {
                Ok(agent) => Some(agent),
                Err(e) => {
                    if made {
                        self.discard_workspace(&workspace).await;
                    }
                    return Err(e);
                }
            },
        };
        store.record_work_start(
            &start.key,
            &workspace.id,
            agent.as_ref().map(|a| &a.session),
        )?;
        self.work_changed();
        Ok((workspace, agent))
    }

    async fn start_agent(
        self: &Arc<Self>,
        workspace: &WorkspaceInfo,
        spec: WorkAgentSpec,
        key: &str,
        parent: Option<SessionId>,
    ) -> Result<WorkAgentInfo, OpError> {
        let store = self.journal.store();
        let title = spec
            .title
            .as_deref()
            .and_then(title_from)
            .or_else(|| title_from(&spec.text))
            .unwrap_or_else(|| "Coding agent".into());
        let bot = BotId(self.default_bot());
        let session = store.create_work_session(&bot, &workspace.path, &title)?;
        let row = AgentRow {
            session: session.clone(),
            workspace: workspace.id.clone(),
            provider: spec.provider,
            model: spec.model,
            effort: spec.effort,
            mode: spec.mode,
            parent,
            native: false,
            native_id: None,
            error: None,
            archived: false,
            title,
            status: SessionStatus::Idle,
            created_ms: 0,
            updated_ms: 0,
        };
        let sent = async {
            store.add_work_agent(&row)?;
            let copies = match spec.attachments.is_empty() {
                true => Vec::new(),
                // `session_dir` makes the folder: nothing else has, for a new agent.
                false => {
                    let dir = self.session_dir(&session)?;
                    self.ingest_attachments(spec.attachments, dir).await?
                }
            };
            self.work_message(
                &session,
                spec.text,
                key.to_owned(),
                TurnOptions::default(),
                copies,
                true,
                false,
            )
        };
        if let Err(e) = sent.await {
            let _ = store.delete_session(&session);
            let _ = std::fs::remove_dir_all(self.work_attachments_dir(&session));
            return Err(e);
        }
        Ok(self
            .journal
            .store()
            .work_agent(&session)?
            .ok_or_else(|| missing("coding agent"))?
            .info())
    }

    /// `Op::ArchiveWorkspace`.
    async fn archive_workspace(
        self: &Arc<Self>,
        id: &str,
        force: bool,
    ) -> Result<(bool, Vec<String>), OpError> {
        let _one = self.work.structure.lock().await;
        let store = self.journal.store();
        let workspace = store.workspace(id)?.ok_or_else(|| missing("workspace"))?;
        let agents: Vec<AgentRow> = store
            .work_agents()?
            .into_iter()
            .filter(|a| a.workspace == id)
            .collect();
        let path = PathBuf::from(&workspace.path);
        let root = self.worktrees_dir();
        // Only a worktree wot made, that no other workspace uses.
        let remove = workspace.kind == WorkspaceKind::Worktree
            && path.starts_with(&root)
            && !store
                .workspaces()?
                .iter()
                .any(|w| w.id != id && w.path == workspace.path);
        if !force {
            let mut warnings: Vec<String> = agents
                .iter()
                .filter(|a| self.work_is_running(&a.session))
                .map(|a| format!("agent \"{}\" is still working", a.title))
                .collect();
            if remove && path.exists() {
                warnings.extend(self.work_drivers().at_risk(&path).await);
            }
            if !warnings.is_empty() {
                return Ok((false, warnings));
            }
        }
        for agent in &agents {
            self.work_stop_agent(&agent.session).await;
        }
        terminals::close_all(self, &WorkTarget::Workspace { id: id.to_owned() }).await;
        let removed = match remove && path.exists() {
            true => self.work_drivers().remove_worktree(&path, &root).await,
            false => Ok(()),
        };
        if removed.is_ok() {
            for agent in &agents {
                store.archive_work_agent(&agent.session)?;
            }
            store.remove_workspace(id)?;
        }
        // Only now can messages reach them again, if the workspace stayed.
        for agent in &agents {
            self.work_forget_agent(&agent.session);
        }
        removed.map_err(bad)?;
        self.work_changed();
        Ok((true, Vec::new()))
    }

    async fn archive_agent(self: &Arc<Self>, session: &SessionId) -> Result<(), OpError> {
        let _one = self.work.structure.lock().await;
        let store = self.journal.store();
        let all = store.work_agents()?;
        if !all.iter().any(|a| &a.session == session) {
            return Err(missing("coding agent"));
        }
        // Its CLI's own sub-agents go with it.
        let mut gone = vec![session.clone()];
        let mut next = 0;
        while let Some(parent) = gone.get(next).cloned() {
            gone.extend(
                all.iter()
                    .filter(|a| a.native && a.parent.as_ref() == Some(&parent))
                    .map(|a| a.session.clone()),
            );
            next += 1;
        }
        for s in &gone {
            self.work_stop_agent(s).await;
            store.archive_work_agent(s)?;
            self.work_forget_agent(s);
        }
        self.work_changed();
        Ok(())
    }

    /// The part of `Op::WipeAllData` that is Work's. Project folders are never touched.
    pub(crate) fn work_wipe(self: &Arc<Self>) -> [PathBuf; 2] {
        self.work_drop_agents();
        if let Ok(rt) = tokio::runtime::Handle::try_current() {
            for terminal in terminals::list(self) {
                let daemon = self.clone();
                rt.spawn(async move { terminals::close_all(&daemon, &terminal.target).await });
            }
        }
        self.work_changed();
        [self.worktrees_dir(), self.data_sibling("work-attachments")]
    }
}

pub async fn handle(
    daemon: &Arc<Daemon>,
    req_id: &ReqId,
    op: Op,
) -> Result<ServerMessage, OpError> {
    let req_id = req_id.clone();
    match op {
        Op::ListWork => daemon.work_list(req_id),
        Op::AddProject { path } => {
            daemon.add_project(&path).await?;
            daemon.work_list(req_id)
        }
        Op::RemoveProject { project } => {
            daemon.remove_project(&project)?;
            daemon.work_list(req_id)
        }
        Op::ListBranches { project } => {
            let project = daemon
                .journal
                .store()
                .project(&project)?
                .ok_or_else(|| missing("project"))?;
            let branches = daemon
                .work_drivers()
                .branches(Path::new(&project.path))
                .await
                .map_err(bad)?;
            Ok(ServerMessage::Branches { req_id, branches })
        }
        Op::StartWork {
            project,
            placement,
            title,
            agent,
            idempotency_key,
        } => {
            let _one = daemon.work.structure.lock().await;
            let (workspace, agent) = daemon
                .start_work(Start {
                    project,
                    placement,
                    title,
                    agent,
                    key: idempotency_key,
                    parent: None,
                })
                .await?;
            Ok(ServerMessage::WorkStarted {
                req_id,
                workspace,
                agent,
            })
        }
        Op::RenameWorkspace { workspace, title } => {
            let title = title_from(&title).ok_or_else(|| bad("that cannot be a title"))?;
            if !daemon
                .journal
                .store()
                .rename_workspace(&workspace, &title)?
            {
                return Err(missing("workspace"));
            }
            daemon.work_changed();
            Ok(ServerMessage::Ack { req_id })
        }
        Op::ArchiveWorkspace { workspace, force } => {
            let (archived, warnings) = daemon.archive_workspace(&workspace, force).await?;
            Ok(ServerMessage::WorkArchive {
                req_id,
                archived,
                warnings,
            })
        }
        Op::ArchiveWorkAgent { session } => {
            daemon.archive_agent(&session).await?;
            Ok(ServerMessage::Ack { req_id })
        }
        Op::AnswerQuestion {
            session,
            question,
            answers,
        } => {
            daemon.work_answer(&session, question, answers)?;
            Ok(ServerMessage::Ack { req_id })
        }
        _ => Err(not_built()),
    }
}

/// The directory of a workspace or chat that still exists. Every side-panel op and terminal goes
/// through this, so none of them can name a path of its own.
pub fn directory(daemon: &Daemon, target: &WorkTarget) -> Result<PathBuf, OpError> {
    let store = daemon.journal.store();
    let workspace = |id: &str| -> Result<PathBuf, OpError> {
        let w = store.workspace(id)?.ok_or_else(|| missing("workspace"))?;
        Ok(PathBuf::from(w.path))
    };
    let dir = match target {
        WorkTarget::Workspace { id } => workspace(id)?,
        WorkTarget::Session { id } => match store.work_agent(id)? {
            Some(agent) => workspace(&agent.workspace)?,
            None => daemon.session_dir(id)?,
        },
    };
    dir.canonicalize()
        .ok()
        .filter(|d| d.is_dir() && !daemon.in_vault(d))
        .ok_or_else(|| bad(format!("the folder no longer exists: {}", dir.display())))
}

/// An agent may not ask less than whoever starts it.
fn laxness(mode: ApprovalMode) -> u8 {
    match mode {
        ApprovalMode::Ask => 0,
        ApprovalMode::Auto => 1,
        ApprovalMode::Yolo => 2,
    }
}
