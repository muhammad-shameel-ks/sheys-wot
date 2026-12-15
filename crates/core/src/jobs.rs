//! Jobs: work a wot owns that runs on a cron schedule without anyone typing a message.
//!
//! Two kinds, both tied to one wot and neither reporting back to it:
//! * `agent`: a sub-agent does `task` (fresh context each run, plus the summaries of its last runs).
//! * `script`: a shell script runs with no AI.
//!
//! The outcome of every run is recorded (see `RunInfo`); the wot reads the job list and run history
//! when asked. The cron expression has 5 fields and uses the daemon's local time zone. A run missed
//! while the daemon was down happens once on startup if it is less than 12 hours late.

use std::io;
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::Mutex;
use std::time::SystemTime;

use chrono::{Local, TimeZone};
use croner::Cron;
use serde::{Deserialize, Serialize};
use wot_protocol::RunStatus;

/// A missed run older than this is skipped instead of run late.
pub const MAX_LATE_MS: i64 = 12 * 60 * 60 * 1000;
pub const MAX_PER_BOT: usize = 20;
const MAX_PROMPT: usize = 4000;

pub const AGENT: &str = "agent";
pub const SCRIPT: &str = "script";
/// How many runs of a job are kept.
pub const KEEP_RUNS: u32 = 30;
const MAX_SCRIPT: usize = 16 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Job {
    pub id: String,
    pub bot: String,
    pub name: String,
    /// `agent` or `script`.
    pub kind: String,
    pub cron: String,
    /// agent: the sub-agent's task.
    #[serde(default)]
    pub task: String,
    /// script: what `sh -c` runs. Only changes through an approved operation.
    #[serde(default)]
    pub script: String,
    /// script: vault secrets exposed as environment variables.
    #[serde(default)]
    pub secrets: Vec<String>,
    pub enabled: bool,
    pub created_ms: i64,
    /// `None` = nothing will run (disabled or the expression has no future match).
    pub next_run_ms: Option<i64>,
    #[serde(default)]
    pub last_run_ms: Option<i64>,
    #[serde(default)]
    pub last_status: Option<RunStatus>,
    #[serde(default)]
    pub last_summary: Option<String>,
}

/// What `add` needs.
pub struct NewJob<'a> {
    pub bot: &'a str,
    pub name: &'a str,
    pub kind: &'a str,
    pub cron: &'a str,
    pub task: &'a str,
    pub script: &'a str,
    pub secrets: &'a [String],
}

#[derive(Debug, thiserror::Error)]
pub enum ScheduleError {
    #[error("{0}")]
    Invalid(String),
    #[error("schedule storage: {0}")]
    Io(#[from] io::Error),
}

fn parse(cron: &str) -> Result<Cron, ScheduleError> {
    if cron.split_whitespace().count() != 5 && !cron.trim().starts_with('@') {
        return Err(ScheduleError::Invalid(
            "use a 5-field cron expression: minute hour day-of-month month day-of-week, e.g. `0 9 * * 1-5`".into(),
        ));
    }
    Cron::from_str(cron.trim())
        .map_err(|e| ScheduleError::Invalid(format!("bad cron expression: {e}")))
}

/// The first run strictly after `after_ms`.
pub fn next_after(cron: &str, after_ms: i64) -> Result<Option<i64>, ScheduleError> {
    let c = parse(cron)?;
    let Some(t) = Local.timestamp_millis_opt(after_ms).single() else {
        return Ok(None);
    };
    Ok(c.find_next_occurrence(&t, false)
        .ok()
        .map(|n| n.timestamp_millis()))
}

/// The shortest gap between two consecutive runs over the next few runs, in minutes.
pub fn min_interval_minutes(cron: &str, from_ms: i64) -> Result<Option<i64>, ScheduleError> {
    let mut best: Option<i64> = None;
    let mut at = from_ms;
    let mut prev: Option<i64> = None;
    for _ in 0..12 {
        let Some(n) = next_after(cron, at)? else {
            break;
        };
        if let Some(p) = prev {
            let gap = (n - p) / 60_000;
            best = Some(best.map_or(gap, |b| b.min(gap)));
        }
        prev = Some(n);
        at = n;
    }
    Ok(best)
}

/// `2026-12-09 09:00` in the daemon's time zone.
pub fn fmt_local(ms: i64) -> String {
    Local
        .timestamp_millis_opt(ms)
        .single()
        .map_or_else(|| "?".into(), |t| t.format("%Y-%m-%d %H:%M").to_string())
}

/// Parsed jobs plus the file key (mtime + length) they were read at.
type JobsCache = Option<(Option<(SystemTime, u64)>, Vec<Job>)>;

pub struct Jobs {
    path: PathBuf,
    lock: Mutex<()>,
    /// Parsed jobs keyed by the file's (mtime, len), so the daemon's
    /// 20-second `take_due` tick stats the file instead of re-reading
    /// and re-parsing it every time. External writes (the CLI saving
    /// the same file) change the key and are picked up on the next
    /// load; `save` refreshes the entry it just wrote. (Same key the
    /// daemon's own jobs cache uses, one layer down.)
    cache: Mutex<JobsCache>,
}

impl Jobs {
    pub fn open(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            lock: Mutex::new(()),
            cache: Mutex::new(None),
        }
    }

    fn file_key(&self) -> Option<(SystemTime, u64)> {
        std::fs::metadata(&self.path)
            .ok()
            .and_then(|m| m.modified().ok().map(|t| (t, m.len())))
    }

    fn load(&self) -> Result<Vec<Job>, ScheduleError> {
        let key = self.file_key();
        {
            let cache = self.cache.lock().expect("jobs cache poisoned");
            if let Some((k, all)) = cache.as_ref()
                && *k == key
            {
                return Ok(all.clone());
            }
        }
        let all = match std::fs::read(&self.path) {
            Ok(b) => {
                serde_json::from_slice(&b).map_err(|e| ScheduleError::Invalid(e.to_string()))?
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e.into()),
        };
        // Only cache when the file stood still across the read.
        if self.file_key() == key {
            *self.cache.lock().expect("jobs cache poisoned") = Some((key, all.clone()));
        }
        Ok(all)
    }

    fn save(&self, all: &[Job]) -> Result<(), ScheduleError> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = self.path.with_extension("tmp");
        std::fs::write(
            &tmp,
            serde_json::to_vec_pretty(all).map_err(|e| ScheduleError::Invalid(e.to_string()))?,
        )?;
        std::fs::rename(tmp, &self.path)?;
        *self.cache.lock().expect("jobs cache poisoned") = Some((self.file_key(), all.to_vec()));
        Ok(())
    }

    pub fn list(&self) -> Result<Vec<Job>, ScheduleError> {
        let _g = self.lock.lock().expect("jobs poisoned");
        self.load()
    }

    /// Forget every job of one wot (when the wot is deleted).
    pub fn delete_bot(&self, bot: &str) -> Result<(), ScheduleError> {
        let _g = self.lock.lock().expect("jobs poisoned");
        let mut all = self.load()?;
        let before = all.len();
        all.retain(|j| j.bot != bot);
        if all.len() == before {
            return Ok(());
        }
        self.save(&all)
    }

    /// Debug reset: forget every job (the file is rewritten as `[]`).
    pub fn wipe_all(&self) -> Result<(), ScheduleError> {
        let _g = self.lock.lock().expect("jobs poisoned");
        self.save(&[])
    }

    /// Create a job. `min_minutes` is the shortest allowed gap between runs.
    pub fn add(&self, n: &NewJob<'_>, min_minutes: i64, now_ms: i64) -> Result<Job, ScheduleError> {
        let name = n.name.trim();
        if name.is_empty()
            || name.len() > 60
            || !name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == ' ')
        {
            return Err(ScheduleError::Invalid(
                "a job needs a short name (letters, digits, - _ and spaces)".into(),
            ));
        }
        let (task, script) = (n.task.trim(), n.script.trim());
        match n.kind {
            AGENT => {
                if task.is_empty() || task.len() > MAX_PROMPT {
                    return Err(ScheduleError::Invalid(format!(
                        "an agent job needs a task of 1 to {MAX_PROMPT} characters"
                    )));
                }
            }
            SCRIPT => {
                if script.is_empty() || script.len() > MAX_SCRIPT {
                    return Err(ScheduleError::Invalid(format!(
                        "a script job needs a script of 1 to {MAX_SCRIPT} characters"
                    )));
                }
                if n.secrets.iter().any(|s| !crate::vault::valid_name(s)) {
                    return Err(ScheduleError::Invalid("bad secret name".into()));
                }
            }
            _ => {
                return Err(ScheduleError::Invalid(
                    "kind must be `agent` (a sub-agent does a task) or `script` (runs with no AI)"
                        .into(),
                ));
            }
        }
        let next = next_after(n.cron, now_ms)?
            .ok_or_else(|| ScheduleError::Invalid("that expression never runs".into()))?;
        if let Some(gap) = min_interval_minutes(n.cron, now_ms)?
            && gap < min_minutes
        {
            return Err(ScheduleError::Invalid(format!(
                "runs would be {gap} minutes apart; the minimum is {min_minutes}"
            )));
        }
        let _g = self.lock.lock().expect("jobs poisoned");
        let mut all = self.load()?;
        if all.iter().any(|s| s.bot == n.bot && s.name == name) {
            return Err(ScheduleError::Invalid(format!("{name} already exists")));
        }
        if all.iter().filter(|s| s.bot == n.bot).count() >= MAX_PER_BOT {
            return Err(ScheduleError::Invalid(format!(
                "at most {MAX_PER_BOT} jobs per wot"
            )));
        }
        let j = Job {
            id: format!("job-{now_ms:x}{:x}", all.len()),
            bot: n.bot.to_owned(),
            name: name.to_owned(),
            kind: n.kind.to_owned(),
            cron: n.cron.trim().to_owned(),
            task: task.to_owned(),
            script: script.to_owned(),
            secrets: n.secrets.to_vec(),
            enabled: true,
            created_ms: now_ms,
            next_run_ms: Some(next),
            last_run_ms: None,
            last_status: None,
            last_summary: None,
        };
        all.push(j.clone());
        self.save(&all)?;
        Ok(j)
    }

    /// Find by id, or by `bot` + name.
    fn find<'a>(all: &'a mut [Job], key: &str, bot: Option<&str>) -> Option<&'a mut Job> {
        all.iter_mut()
            .find(|s| s.id == key || (Some(s.bot.as_str()) == bot && s.name == key))
    }

    pub fn remove(&self, key: &str, bot: Option<&str>) -> Result<bool, ScheduleError> {
        let _g = self.lock.lock().expect("jobs poisoned");
        let mut all = self.load()?;
        let Some(id) = Self::find(&mut all, key, bot).map(|s| s.id.clone()) else {
            return Ok(false);
        };
        all.retain(|s| s.id != id);
        self.save(&all)?;
        Ok(true)
    }

    pub fn set_enabled(
        &self,
        key: &str,
        bot: Option<&str>,
        enabled: bool,
        now_ms: i64,
    ) -> Result<bool, ScheduleError> {
        let _g = self.lock.lock().expect("jobs poisoned");
        let mut all = self.load()?;
        let Some(s) = Self::find(&mut all, key, bot) else {
            return Ok(false);
        };
        s.enabled = enabled;
        s.next_run_ms = if enabled {
            next_after(&s.cron, now_ms)?
        } else {
            None
        };
        self.save(&all)?;
        Ok(true)
    }

    pub fn get(&self, key: &str, bot: Option<&str>) -> Result<Option<Job>, ScheduleError> {
        let _g = self.lock.lock().expect("jobs poisoned");
        Ok(Self::find(&mut self.load()?, key, bot).map(|s| s.clone()))
    }

    /// Enabled jobs whose time has come. Each is advanced to its next run right away (so a crash
    /// cannot make it fire twice); the number is how late the run is.
    pub fn take_due(&self, now_ms: i64) -> Result<Vec<(Job, i64)>, ScheduleError> {
        let _g = self.lock.lock().expect("jobs poisoned");
        let mut all = self.load()?;
        let mut due = Vec::new();
        for s in &mut all {
            let Some(at) = s.next_run_ms else { continue };
            if !s.enabled || at > now_ms {
                continue;
            }
            due.push((s.clone(), now_ms - at));
            s.next_run_ms = next_after(&s.cron, now_ms)?;
        }
        if !due.is_empty() {
            self.save(&all)?;
        }
        Ok(due)
    }

    /// Record the outcome of a run on the job.
    pub fn record_run(
        &self,
        id: &str,
        now_ms: i64,
        status: RunStatus,
        summary: &str,
    ) -> Result<(), ScheduleError> {
        let _g = self.lock.lock().expect("jobs poisoned");
        let mut all = self.load()?;
        if let Some(s) = Self::find(&mut all, id, None) {
            s.last_run_ms = Some(now_ms);
            s.last_status = Some(status);
            s.last_summary = Some(summary.chars().take(300).collect());
            self.save(&all)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::testutil::TempDir;

    const H: i64 = 3_600_000;

    fn new<'a>(bot: &'a str, name: &'a str, cron: &'a str) -> NewJob<'a> {
        NewJob {
            bot,
            name,
            kind: AGENT,
            cron,
            task: "Post today's update",
            script: "",
            secrets: &[],
        }
    }

    #[test]
    fn cron_is_validated_and_the_next_run_is_in_the_future() {
        let now = 1_800_000_000_000;
        let n = next_after("0 9 * * *", now).unwrap().unwrap();
        assert!(n > now && n - now <= 24 * H + H);
        assert!(next_after("nonsense", now).is_err());
        assert!(next_after("* * *", now).is_err());
        assert_eq!(min_interval_minutes("*/5 * * * *", now).unwrap(), Some(5));
        assert_eq!(min_interval_minutes("0 9 * * *", now).unwrap(), Some(1440));
    }

    #[test]
    fn both_kinds_are_validated() {
        let d = TempDir::new();
        let s = Jobs::open(d.path().join("jobs.json"));
        let now = 1_800_000_000_000;
        let mut j = new("ada", "x", "0 9 * * *");
        j.task = "";
        assert!(s.add(&j, 1, now).is_err(), "agent job needs a task");
        let mut j = new("ada", "x", "0 9 * * *");
        j.kind = SCRIPT;
        assert!(s.add(&j, 1, now).is_err(), "script job needs a script");
        j.script = "echo hi";
        let bad = ["bad name".to_owned()];
        j.secrets = &bad;
        assert!(s.add(&j, 1, now).is_err());
        j.secrets = &[];
        let ok = s.add(&j, 1, now).unwrap();
        assert_eq!(ok.kind, SCRIPT);
        j.kind = "other";
        j.name = "y";
        assert!(s.add(&j, 1, now).is_err());
        assert!(s.add(&new("ada", "bad/name", "0 9 * * *"), 1, now).is_err());
    }

    #[test]
    fn add_list_pause_run_and_remove() {
        let d = TempDir::new();
        let s = Jobs::open(d.path().join("jobs.json"));
        let now = 1_800_000_000_000;
        assert!(
            s.add(&new("ada", "x", "*/5 * * * *"), 60, now).is_err(),
            "too frequent"
        );
        let a = s
            .add(&new("ada", "linkedin", "0 9 * * 1-5"), 60, now)
            .unwrap();
        assert!(
            s.add(&new("ada", "linkedin", "0 10 * * *"), 60, now)
                .is_err(),
            "duplicate"
        );
        assert!(
            s.add(&new("bob", "linkedin", "0 10 * * *"), 60, now)
                .is_ok()
        );
        assert_eq!(s.list().unwrap().len(), 2);

        assert!(s.take_due(now).unwrap().is_empty());
        let at = a.next_run_ms.unwrap();
        let due: Vec<_> = s
            .take_due(at + 5_000)
            .unwrap()
            .into_iter()
            .filter(|(x, _)| x.bot == "ada")
            .collect();
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].1, 5_000);
        assert!(
            s.take_due(at + 6_000)
                .unwrap()
                .iter()
                .all(|(x, _)| x.bot != "ada"),
            "does not fire twice"
        );
        s.record_run(&a.id, at, RunStatus::Failed, "boom").unwrap();
        let got = s.get(&a.id, None).unwrap().unwrap();
        assert_eq!(got.last_status, Some(RunStatus::Failed));
        assert!(got.next_run_ms.unwrap() > at);

        assert!(s.set_enabled(&a.id, None, false, now).unwrap());
        assert!(
            s.take_due(at + 10 * 24 * H)
                .unwrap()
                .iter()
                .all(|(x, _)| x.id != a.id)
        );
        assert!(s.remove("linkedin", Some("bob")).unwrap());
        assert!(!s.remove("linkedin", Some("bob")).unwrap());
        assert_eq!(s.list().unwrap().len(), 1);
    }

    #[test]
    fn cache_picks_up_an_external_write() {
        let d = TempDir::new();
        let path = d.path().join("jobs.json");
        let s = Jobs::open(&path);
        let now = 1_800_000_000_000;
        let a = s.add(&new("ada", "x", "0 9 * * *"), 60, now).unwrap();
        assert!(s.list().unwrap()[0].enabled, "first load caches the job");

        // Another handle saving the same file (the CLI) changes the
        // mtime+len key: this instance must see it without a restart.
        let other = Jobs::open(&path);
        assert!(other.set_enabled(&a.id, None, false, now).unwrap());
        let got = s.list().unwrap();
        assert!(!got[0].enabled, "external save invalidates the cache");
        assert!(
            s.take_due(a.next_run_ms.unwrap() + H)
                .unwrap()
                .iter()
                .all(|(x, _)| x.id != a.id),
            "take_due uses the refreshed list, not the stale cache"
        );
    }
}
