//! Work's tables, in the same database as the event log.
//!
//! An agent's transcript, status and title are its `sessions` row (`kind = 'work'`); these tables
//! hold only what Work adds.

use rusqlite::{OptionalExtension, Row, params};
use serde::{Serialize, de::DeserializeOwned};
use wot_protocol::{
    ApprovalMode, BotId, EffortChoice, KIND_WORK, ProjectInfo, SessionId, SessionStatus,
    WorkAgentInfo, WorkspaceInfo, WorkspaceKind,
};

use crate::store::{Result, Store};

pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS work_projects (
    id TEXT PRIMARY KEY, name TEXT NOT NULL, path TEXT NOT NULL UNIQUE,
    is_git INTEGER NOT NULL, default_base TEXT, created_ms INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS work_workspaces (
    id TEXT PRIMARY KEY, project TEXT NOT NULL, title TEXT NOT NULL, kind TEXT NOT NULL,
    path TEXT NOT NULL, branch TEXT, base TEXT, created_by TEXT,
    created_ms INTEGER NOT NULL, updated_ms INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS work_agents (
    session TEXT PRIMARY KEY, workspace TEXT NOT NULL, provider TEXT NOT NULL, model TEXT,
    effort TEXT, mode TEXT NOT NULL, parent TEXT, native INTEGER NOT NULL DEFAULT 0,
    native_id TEXT, error TEXT, archived INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS work_starts (
    key TEXT PRIMARY KEY, workspace TEXT NOT NULL, session TEXT
);
CREATE TABLE IF NOT EXISTS work_reports (
    key TEXT PRIMARY KEY, parent TEXT NOT NULL, text TEXT NOT NULL
);
";

/// Rows `Store::wipe_all` clears besides the log.
pub(crate) const TABLES: &[&str] = &[
    "work_projects",
    "work_workspaces",
    "work_agents",
    "work_starts",
    "work_reports",
];

/// One coding agent.
#[derive(Debug, Clone, PartialEq)]
pub struct AgentRow {
    pub session: SessionId,
    pub workspace: String,
    pub provider: String,
    pub model: Option<String>,
    pub effort: Option<EffortChoice>,
    pub mode: ApprovalMode,
    pub parent: Option<SessionId>,
    /// The CLI's own sub-agent: read only.
    pub native: bool,
    /// The CLI's own session id.
    pub native_id: Option<String>,
    pub error: Option<String>,
    pub archived: bool,
    // From the session row; ignored by `add_work_agent`.
    pub title: String,
    pub status: SessionStatus,
    pub created_ms: i64,
    pub updated_ms: i64,
}

impl AgentRow {
    pub fn info(&self) -> WorkAgentInfo {
        WorkAgentInfo {
            session: self.session.clone(),
            workspace: self.workspace.clone(),
            title: self.title.clone(),
            provider: self.provider.clone(),
            model: self.model.clone(),
            effort: self.effort,
            mode: self.mode,
            status: self.status,
            parent: self.parent.clone(),
            native: self.native,
            error: self.error.clone(),
            created_at_ms: self.created_ms,
            updated_at_ms: self.updated_ms,
        }
    }
}

/// A report waiting to reach the chat or agent that started an agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub key: String,
    pub parent: SessionId,
    pub text: String,
}

/// A serde unit enum as its stored string, and back.
fn word<T: Serialize>(v: &T) -> String {
    serde_json::to_value(v)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

fn unword<T: DeserializeOwned>(s: String) -> Option<T> {
    serde_json::from_value(serde_json::Value::String(s)).ok()
}

fn project_row(r: &Row<'_>) -> rusqlite::Result<ProjectInfo> {
    Ok(ProjectInfo {
        id: r.get(0)?,
        name: r.get(1)?,
        path: r.get(2)?,
        is_git: r.get(3)?,
        default_base: r.get(4)?,
        created_at_ms: r.get(5)?,
    })
}

fn workspace_row(r: &Row<'_>) -> rusqlite::Result<WorkspaceInfo> {
    Ok(WorkspaceInfo {
        id: r.get(0)?,
        project: r.get(1)?,
        title: r.get(2)?,
        kind: unword(r.get(3)?).unwrap_or(WorkspaceKind::Local),
        path: r.get(4)?,
        branch: r.get(5)?,
        base: r.get(6)?,
        created_by: r.get::<_, Option<String>>(7)?.map(SessionId),
        created_at_ms: r.get(8)?,
        updated_at_ms: r.get(9)?,
    })
}

const AGENTS: &str = "SELECT a.session, a.workspace, a.provider, a.model, a.effort, a.mode,
    a.parent, a.native, a.native_id, a.error, a.archived, s.title, s.status, s.created_ms,
    s.updated_ms FROM work_agents a JOIN sessions s ON s.id = a.session ";

fn agent_row(r: &Row<'_>) -> rusqlite::Result<AgentRow> {
    Ok(AgentRow {
        session: SessionId(r.get(0)?),
        workspace: r.get(1)?,
        provider: r.get(2)?,
        model: r.get(3)?,
        effort: r.get::<_, Option<String>>(4)?.and_then(unword),
        mode: unword(r.get(5)?).unwrap_or(ApprovalMode::Ask),
        parent: r.get::<_, Option<String>>(6)?.map(SessionId),
        native: r.get(7)?,
        native_id: r.get(8)?,
        error: r.get(9)?,
        archived: r.get(10)?,
        title: r.get::<_, Option<String>>(11)?.unwrap_or_default(),
        status: unword(r.get(12)?).unwrap_or(SessionStatus::Idle),
        created_ms: r.get(13)?,
        updated_ms: r.get(14)?,
    })
}

impl Store {
    fn rows<T>(
        &self,
        sql: &str,
        args: impl rusqlite::Params,
        map: fn(&Row<'_>) -> rusqlite::Result<T>,
    ) -> Result<Vec<T>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(sql)?;
        let rows = stmt.query_map(args, map)?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    fn run(&self, sql: &str, args: impl rusqlite::Params) -> Result<usize> {
        Ok(self.conn().execute(sql, args)?)
    }

    /// The same folder twice is the same project: an existing path is left as it is.
    pub fn add_project(&self, p: &ProjectInfo) -> Result<()> {
        self.run(
            "INSERT OR IGNORE INTO work_projects VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                p.id,
                p.name,
                p.path,
                p.is_git,
                p.default_base,
                p.created_at_ms
            ],
        )?;
        Ok(())
    }

    pub fn projects(&self) -> Result<Vec<ProjectInfo>> {
        self.rows(
            "SELECT * FROM work_projects ORDER BY created_ms, id",
            [],
            project_row,
        )
    }

    pub fn project(&self, id: &str) -> Result<Option<ProjectInfo>> {
        Ok(self
            .rows(
                "SELECT * FROM work_projects WHERE id = ?1",
                params![id],
                project_row,
            )?
            .pop())
    }

    pub fn remove_project(&self, id: &str) -> Result<()> {
        self.run("DELETE FROM work_projects WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn add_workspace(&self, w: &WorkspaceInfo) -> Result<()> {
        self.run(
            "INSERT INTO work_workspaces VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                w.id,
                w.project,
                w.title,
                word(&w.kind),
                w.path,
                w.branch,
                w.base,
                w.created_by.as_ref().map(|s| &s.0),
                w.created_at_ms,
                w.updated_at_ms
            ],
        )?;
        Ok(())
    }

    pub fn workspaces(&self) -> Result<Vec<WorkspaceInfo>> {
        self.rows(
            "SELECT * FROM work_workspaces ORDER BY created_ms, id",
            [],
            workspace_row,
        )
    }

    pub fn workspace(&self, id: &str) -> Result<Option<WorkspaceInfo>> {
        Ok(self
            .rows(
                "SELECT * FROM work_workspaces WHERE id = ?1",
                params![id],
                workspace_row,
            )?
            .pop())
    }

    pub fn rename_workspace(&self, id: &str, title: &str) -> Result<bool> {
        Ok(self.run(
            "UPDATE work_workspaces SET title = ?2 WHERE id = ?1",
            params![id, title],
        )? > 0)
    }

    pub fn touch_workspace(&self, id: &str, now: i64) -> Result<()> {
        self.run(
            "UPDATE work_workspaces SET updated_ms = ?2 WHERE id = ?1",
            params![id, now],
        )?;
        Ok(())
    }

    pub fn remove_workspace(&self, id: &str) -> Result<()> {
        self.run("DELETE FROM work_workspaces WHERE id = ?1", params![id])?;
        Ok(())
    }

    /// The session of a coding agent working in `dir`.
    pub fn create_work_session(&self, bot: &BotId, dir: &str, title: &str) -> Result<SessionId> {
        let id = self.create_session(bot, Some(dir))?;
        self.run(
            "UPDATE sessions SET kind = ?2, title = ?3, title_source = 'auto' WHERE id = ?1",
            params![id.0, KIND_WORK, title],
        )?;
        Ok(id)
    }

    pub fn add_work_agent(&self, a: &AgentRow) -> Result<()> {
        self.run(
            "INSERT INTO work_agents (session, workspace, provider, model, effort, mode, parent, native)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                a.session.0,
                a.workspace,
                a.provider,
                a.model,
                a.effort.as_ref().map(word),
                word(&a.mode),
                a.parent.as_ref().map(|s| &s.0),
                a.native
            ],
        )?;
        Ok(())
    }

    /// Archived ones too.
    pub fn work_agent(&self, session: &SessionId) -> Result<Option<AgentRow>> {
        Ok(self
            .rows(
                &format!("{AGENTS}WHERE a.session = ?1"),
                params![session.0],
                agent_row,
            )?
            .pop())
    }

    /// Every agent still in a workspace, oldest first.
    pub fn work_agents(&self) -> Result<Vec<AgentRow>> {
        self.rows(
            &format!("{AGENTS}WHERE a.archived = 0 ORDER BY s.created_ms, s.id"),
            [],
            agent_row,
        )
    }

    pub fn set_work_options(
        &self,
        session: &SessionId,
        model: Option<&str>,
        effort: Option<EffortChoice>,
        mode: ApprovalMode,
    ) -> Result<()> {
        self.run(
            "UPDATE work_agents SET model = ?2, effort = ?3, mode = ?4 WHERE session = ?1",
            params![session.0, model, effort.as_ref().map(word), word(&mode)],
        )?;
        Ok(())
    }

    pub fn set_work_native_id(&self, session: &SessionId, id: Option<&str>) -> Result<()> {
        self.run(
            "UPDATE work_agents SET native_id = ?2 WHERE session = ?1",
            params![session.0, id],
        )?;
        Ok(())
    }

    pub fn set_work_error(&self, session: &SessionId, error: Option<&str>) -> Result<()> {
        self.run(
            "UPDATE work_agents SET error = ?2 WHERE session = ?1",
            params![session.0, error],
        )?;
        Ok(())
    }

    pub fn archive_work_agent(&self, session: &SessionId) -> Result<()> {
        self.run(
            "UPDATE work_agents SET archived = 1 WHERE session = ?1",
            params![session.0],
        )?;
        Ok(())
    }

    /// What `Op::StartWork` with this key made: workspace and agent session.
    pub fn work_start(&self, key: &str) -> Result<Option<(String, Option<SessionId>)>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT workspace, session FROM work_starts WHERE key = ?1",
                params![key],
                |r| Ok((r.get(0)?, r.get::<_, Option<String>>(1)?.map(SessionId))),
            )
            .optional()?)
    }

    pub fn record_work_start(
        &self,
        key: &str,
        workspace: &str,
        session: Option<&SessionId>,
    ) -> Result<()> {
        self.run(
            "INSERT OR REPLACE INTO work_starts VALUES (?1, ?2, ?3)",
            params![key, workspace, session.map(|s| &s.0)],
        )?;
        Ok(())
    }

    pub fn add_work_report(&self, r: &Report) -> Result<()> {
        self.run(
            "INSERT OR IGNORE INTO work_reports VALUES (?1, ?2, ?3)",
            params![r.key, r.parent.0, r.text],
        )?;
        Ok(())
    }

    pub fn work_reports(&self) -> Result<Vec<Report>> {
        self.rows("SELECT key, parent, text FROM work_reports", [], |r| {
            Ok(Report {
                key: r.get(0)?,
                parent: SessionId(r.get(1)?),
                text: r.get(2)?,
            })
        })
    }

    pub fn remove_work_report(&self, key: &str) -> Result<()> {
        self.run("DELETE FROM work_reports WHERE key = ?1", params![key])?;
        Ok(())
    }

    /// Coding agents outlive the wot that stopped being the default one: move them to `to`.
    pub fn move_work_sessions(&self, from: &BotId, to: &BotId) -> Result<()> {
        self.run(
            "UPDATE sessions SET bot = ?2 WHERE bot = ?1 AND kind = ?3",
            params![from.0, to.0, KIND_WORK],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agents_round_trip_and_wipe_clears_work() {
        let s = Store::open_in_memory().unwrap();
        let bot = BotId("default".into());
        let session = s.create_work_session(&bot, "/p", "Fix it").unwrap();
        let mut row = AgentRow {
            session: session.clone(),
            workspace: "w".into(),
            provider: "opencode".into(),
            model: None,
            effort: Some(EffortChoice::High),
            mode: ApprovalMode::Auto,
            parent: None,
            native: false,
            native_id: None,
            error: None,
            archived: false,
            title: String::new(),
            status: SessionStatus::Idle,
            created_ms: 0,
            updated_ms: 0,
        };
        s.add_work_agent(&row).unwrap();
        let got = s.work_agent(&session).unwrap().unwrap();
        (row.title, row.created_ms, row.updated_ms) =
            ("Fix it".into(), got.created_ms, got.updated_ms);
        assert_eq!(got, row);
        assert_eq!(s.session_kind(&session).unwrap().as_deref(), Some("work"));

        s.archive_work_agent(&session).unwrap();
        assert!(s.work_agents().unwrap().is_empty());
        s.record_work_start("k", "w", Some(&session)).unwrap();
        s.wipe_all().unwrap();
        assert!(s.work_agent(&session).unwrap().is_none());
        assert!(s.work_start("k").unwrap().is_none());
    }
}
