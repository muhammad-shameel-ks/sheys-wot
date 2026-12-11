//! Secret vault wire types. A secret's value only ever travels *to* the daemon (`SubmitSecret`,
//! `SetSecret`); it is never in an event, a snapshot, a list reply or a log line.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{ToolCallId, TurnId};

/// A secret being typed by the user. `Debug` never prints it.
#[derive(Clone, PartialEq, Eq, TS)]
#[ts(
    export,
    export_to = "../../../apps/web/src/generated/",
    type = "string"
)]
pub struct SecretValue(pub String);

impl Serialize for SecretValue {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for SecretValue {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        String::deserialize(d).map(SecretValue)
    }
}

impl std::fmt::Debug for SecretValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretValue(<redacted>)")
    }
}

/// A wot asking the user for a secret (shown as an input field, not a chat message).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct SecretRequest {
    pub id: String,
    pub turn: TurnId,
    pub call: ToolCallId,
    /// Environment-variable style, e.g. `GITHUB_TOKEN`.
    pub name: String,
    /// What it is for and where to get it, written by the wot.
    pub description: String,
    /// Stored for every wot instead of just the asking one.
    pub shared: bool,
    /// Hosts the wot expects to send it to (e.g. `api.linkedin.com`). Only a suggestion: the user
    /// decides what to allow.
    #[serde(default)]
    pub hosts: Vec<String>,
}

/// A stored secret, without its value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct SecretInfo {
    pub name: String,
    pub description: String,
    pub shared: bool,
    /// The user let wots use it without asking each time (a guardian still reviews each use).
    #[serde(default)]
    pub autonomous: bool,
    /// Where it may be sent. Empty = anywhere the user approves.
    #[serde(default)]
    pub hosts: Vec<String>,
    #[ts(type = "number")]
    pub created_ms: i64,
    #[ts(type = "number | null")]
    pub last_used_ms: Option<i64>,
}

/// A scheduled job. `kind` `agent`: a sub-agent does `task` at each run. `kind` `script`: `script`
/// runs with no AI. Either way the result is recorded on the job, not sent to the wot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct JobInfo {
    pub id: String,
    /// The wot that owns the job.
    pub bot: String,
    pub name: String,
    /// `agent` | `script`.
    pub kind: String,
    /// 5-field cron, in the daemon's local time zone.
    pub cron: String,
    /// agent jobs: what the sub-agent should do.
    pub task: String,
    /// script jobs: the shell script that runs.
    pub script: String,
    /// Vault secrets the script gets as environment variables.
    pub secrets: Vec<String>,
    pub enabled: bool,
    #[ts(type = "number | null")]
    pub next_run_ms: Option<i64>,
    /// Status of the most recent run.
    pub last_status: Option<RunStatus>,
    #[ts(type = "number | null")]
    pub last_run_ms: Option<i64>,
    pub last_summary: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub enum RunStatus {
    Running,
    Succeeded,
    Failed,
    /// Stopped because something needed the owner's approval and the guardian was not sure.
    Blocked,
    /// Ran out of steps / tokens or was stopped as stuck.
    Incomplete,
    Cancelled,
}

/// One run of a job, or one delegated sub-agent task.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct RunInfo {
    pub id: String,
    pub bot: String,
    /// `delegate` | `job`.
    pub kind: String,
    pub job_id: Option<String>,
    pub name: String,
    pub task: String,
    pub status: RunStatus,
    /// What the sub-agent reported (or the script's exit code and output tail).
    pub report: String,
    /// The sub-agent's transcript, for agent runs.
    pub session: Option<String>,
    pub parent_session: Option<String>,
    #[ts(type = "number")]
    pub started_ms: i64,
    #[ts(type = "number | null")]
    pub finished_ms: Option<i64>,
    /// Resolved model the sub-agent actually runs (or script runs: `None`).
    #[serde(default)]
    pub model: Option<String>,
    /// Resolved thinking effort, wire-simple/lowercase (`auto` = the
    /// model's own default); `None` for script runs / older rows.
    #[serde(default)]
    pub effort: Option<String>,
    /// Live context usage as a percent of the model's window (e.g. 42.0),
    /// computed by the daemon on read for running runs only — never
    /// persisted. Always serialized; null = no usage reported yet.
    #[serde(default)]
    #[ts(type = "number | null")]
    pub context_pct: Option<f64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_info_without_new_fields_still_deserializes() {
        // Old daemon/rows predate model/effort/context_pct: every new
        // field defaults, so mixed-version wires keep parsing.
        let old = r#"{
            "id":"run-1","bot":"default","kind":"delegate","job_id":null,
            "name":"scout","task":"look","status":"running","report":"",
            "session":"s1","parent_session":"p1","started_ms":10,
            "finished_ms":null
        }"#;
        let run: RunInfo = serde_json::from_str(old).unwrap();
        assert_eq!(run.model, None);
        assert_eq!(run.effort, None);
        assert_eq!(run.context_pct, None);
        assert_eq!(run.name, "scout");
        // New fields always serialize (present-but-null), never omitted.
        let bare = serde_json::to_string(&run).unwrap();
        assert!(bare.contains(r#""model":null"#), "{bare}");
        assert!(bare.contains(r#""effort":null"#), "{bare}");
        assert!(bare.contains(r#""context_pct":null"#), "{bare}");
        let stamped = RunInfo {
            model: Some("cheap-model".into()),
            effort: Some("low".into()),
            context_pct: Some(42.5),
            ..run
        };
        let json = serde_json::to_string(&stamped).unwrap();
        assert!(json.contains(r#""model":"cheap-model""#), "{json}");
        assert!(json.contains(r#""effort":"low""#), "{json}");
        assert!(json.contains(r#""context_pct":42.5"#), "{json}");
        let back: RunInfo = serde_json::from_str(&json).unwrap();
        assert_eq!(back, stamped);
    }
}
