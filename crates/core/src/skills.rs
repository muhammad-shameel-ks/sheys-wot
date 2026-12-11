//! Skills: procedures a wot learns, reuses and keeps improving by itself.
//!
//! A skill is `skills/<name>/SKILL.md`: a small frontmatter (`name`, `description`) and Markdown
//! instructions. Only the one-line descriptions live in the system prompt (progressive
//! disclosure); the wot loads a skill's full text when a task calls for it.
//!
//! Skills are autonomous: a wot creates a skill after working out a reusable procedure, patches
//! it the moment it finds it wrong, and reports whether it worked. Nothing waits for approval.
//! What keeps that safe is that every change is **recorded with the version it replaced and can
//! be reverted in one step**, writes are capped, rate-limited and secret-screened, usage and
//! outcomes are counted, and the dream pass curates skills using those outcome counts.
//!
//! A skill is either private to one wot or **shared** with all of them (`<data>/shared/skills`).
//! The wot decides which when it creates the skill; the user can ask for either, or move it later.

use std::path::{Path, PathBuf};

use crate::memory::{MemoryError, MemoryStore, Result, looks_secret};

pub const MAX_BODY_BYTES: usize = 32 * 1024;
pub const MAX_DESCRIPTION_CHARS: usize = 240;
pub const MAX_INDEX_SKILLS: usize = 40;
/// Changes one wot may make per rolling day; a runaway loop cannot rewrite its whole toolbox.
pub const MAX_CHANGES_PER_DAY: u32 = 30;
const DAY_MS: i64 = 86_400_000;
const SKILL_FILE: &str = "SKILL.md";
const PINNED_FILE: &str = ".pinned";
/// A skill nobody has used for this long is left out of the prompt index (still loadable).
pub const STALE_DAYS: i64 = 30;
/// ...and after this long it is archived (restorable with a revert).
pub const ARCHIVE_DAYS: i64 = 90;
const MAX_DIFF_LINES: usize = 1500;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// Private to one wot.
    Wot,
    /// Shared by every wot.
    Shared,
}

impl Scope {
    pub fn as_str(self) -> &'static str {
        match self {
            Scope::Wot => "wot",
            Scope::Shared => "shared",
        }
    }

    pub fn parse(s: &str) -> Self {
        if s == "shared" {
            Scope::Shared
        } else {
            Scope::Wot
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillInfo {
    pub name: String,
    pub description: String,
    pub scope: Scope,
    pub bytes: usize,
    pub updated_ms: i64,
    /// The user locked it: wots (and background passes) may not change or archive it.
    pub pinned: bool,
}

/// What happened to a skill.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    Create,
    Update,
    /// Housekeeping moved an unused skill out of the way (revert restores it).
    Archive,
}

impl ChangeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ChangeKind::Create => "create",
            ChangeKind::Update => "update",
            ChangeKind::Archive => "archive",
        }
    }
}

/// One recorded change to a skill, with enough to show a diff and to undo it.
#[derive(Debug, Clone)]
pub struct Change {
    pub id: i64,
    pub bot: String,
    pub name: String,
    pub scope: Scope,
    pub kind: ChangeKind,
    pub description: String,
    pub body: String,
    /// The full previous `SKILL.md` (updates only).
    pub previous: Option<String>,
    pub reason: String,
    pub reverted: bool,
    pub created_ms: i64,
    pub source: Option<String>,
    /// The skill's ratings when this change was made.
    pub base_wins: u32,
    pub base_fails: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stats {
    pub loads: u32,
    pub wins: u32,
    pub fails: u32,
    pub last_used_ms: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct NewSkill {
    pub name: String,
    pub description: String,
    pub body: String,
    pub reason: String,
    /// For a new skill: share it with every wot. Existing skills keep their scope.
    pub shared: bool,
    pub source: Option<String>,
}

pub fn valid_name(name: &str) -> bool {
    crate::memory::blocks::valid_slug(name)
}

/// `SKILL.md` text for a skill.
pub fn render(name: &str, description: &str, body: &str) -> String {
    format!(
        "---\nname: {name}\ndescription: {description}\n---\n\n{}\n",
        body.trim()
    )
}

/// Frontmatter values (`description`) and the body of a `SKILL.md`.
pub fn parse(content: &str) -> (Option<String>, String) {
    let Some(rest) = content.strip_prefix("---\n") else {
        return (None, content.trim().to_owned());
    };
    let Some(end) = rest.find("\n---") else {
        return (None, content.trim().to_owned());
    };
    let front = &rest[..end];
    let body = rest[end + 4..].trim_start_matches('\n').trim().to_owned();
    let description = front.lines().find_map(|l| {
        l.strip_prefix("description:")
            .map(|v| v.trim().trim_matches('"').to_owned())
    });
    (description, body)
}

/// Bytes of a `SKILL.md` read just to list it: descriptions live in the
/// frontmatter (max 240 chars by validation), so a head is normally enough.
const LIST_HEAD_BYTES: usize = 8 * 1024;

/// `(description, bytes)` for a listing, reading only the head of the file
/// when the description is decidable from it and the whole file otherwise
/// (no closing frontmatter within the head, a first line running past it,
/// invalid UTF-8, ...). The fallback is the original full-read logic, so
/// listings — prompt-index bytes included — are unchanged.
fn listing_description(path: &Path, meta: Option<&std::fs::Metadata>) -> Option<(String, usize)> {
    use std::io::Read;
    let file_len = meta.map(|m| usize::try_from(m.len()).unwrap_or(usize::MAX));
    let file = std::fs::File::open(path).ok()?;
    let mut buf = Vec::new();
    file.take((LIST_HEAD_BYTES + 1) as u64)
        .read_to_end(&mut buf)
        .ok()?;
    let truncated = buf.len() > LIST_HEAD_BYTES;
    let head_len = buf.len().min(LIST_HEAD_BYTES);
    if let Ok(head) = std::str::from_utf8(&buf[..head_len])
        && let Some(description) = head_description(head, truncated)
    {
        return Some((description, file_len.unwrap_or(head_len)));
    }
    if !truncated {
        // The head was the whole file and it is not valid UTF-8 (or no
        // description was decidable, which the full read below re-checks):
        // invalid UTF-8 means the old listing skipped this skill entirely.
        if std::str::from_utf8(&buf[..head_len]).is_err() {
            return None;
        }
    }
    let content = std::fs::read_to_string(path).ok()?;
    let (description, body) = parse(&content);
    let description = description.unwrap_or_else(|| {
        body.lines()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("")
            .trim()
            .to_owned()
    });
    Some((description, content.len()))
}

/// The listing description decidable from `head`, or `None` when it needs
/// bytes past the head. `truncated` says the file continues past `head`.
fn head_description(head: &str, truncated: bool) -> Option<String> {
    let first_line = |text: &str| -> Option<String> {
        for line in text.split_inclusive('\n') {
            if !line.trim().is_empty() {
                return if truncated && !line.ends_with('\n') {
                    None
                } else {
                    Some(line.trim().to_owned())
                };
            }
        }
        if truncated { None } else { Some(String::new()) }
    };
    let Some(rest) = head.strip_prefix("---\n") else {
        return first_line(head);
    };
    let Some(end) = rest.find("\n---") else {
        return if truncated { None } else { first_line(head) };
    };
    let front = &rest[..end];
    if let Some(description) = front.lines().find_map(|l| {
        l.strip_prefix("description:")
            .map(|v| v.trim().trim_matches('"').to_owned())
    }) {
        return Some(description);
    }
    first_line(rest[end + 4..].trim_start_matches('\n'))
}

fn validate(name: &str, description: &str, body: &str) -> Result<()> {
    let bad = |m: &str| Err(MemoryError::Invalid(m.to_owned()));
    if !valid_name(name) {
        return bad(
            "a skill name is 1-32 characters: a-z, 0-9, '-' or '_', starting with a letter or digit",
        );
    }
    let description = description.trim();
    if description.is_empty() || description.contains('\n') {
        return bad(
            "the description is one short line saying what the skill does and when to use it",
        );
    }
    if description.chars().count() > MAX_DESCRIPTION_CHARS {
        return bad("the description is too long (240 characters max)");
    }
    if body.trim().is_empty() {
        return bad("the skill body is empty");
    }
    if body.len() > MAX_BODY_BYTES {
        return bad("the skill body is too large (32 KiB max)");
    }
    if looks_secret(body) || looks_secret(description) {
        return bad("that looks like it contains a credential; skills must not hold secrets");
    }
    Ok(())
}

/// Unified-style line diff (`+`/`-`/space), with a little context around the changes.
pub fn diff(old: &str, new: &str) -> String {
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    if a.len() > MAX_DIFF_LINES || b.len() > MAX_DIFF_LINES {
        return "(too large to diff; showing the new version only)\n".to_owned()
            + &b.iter().map(|l| format!("+ {l}\n")).collect::<String>();
    }
    // Longest common subsequence table.
    let mut lcs = vec![vec![0u32; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            lcs[i][j] = if a[i] == b[j] {
                lcs[i + 1][j + 1] + 1
            } else {
                lcs[i + 1][j].max(lcs[i][j + 1])
            };
        }
    }
    let mut ops: Vec<(char, &str)> = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            ops.push((' ', a[i]));
            i += 1;
            j += 1;
        } else if i < a.len() && (j == b.len() || lcs[i + 1][j] >= lcs[i][j + 1]) {
            ops.push(('-', a[i]));
            i += 1;
        } else {
            ops.push(('+', b[j]));
            j += 1;
        }
    }
    const CONTEXT: usize = 2;
    let changed: Vec<usize> = ops
        .iter()
        .enumerate()
        .filter(|(_, (c, _))| *c != ' ')
        .map(|(i, _)| i)
        .collect();
    if changed.is_empty() {
        return String::new();
    }
    let mut keep = vec![false; ops.len()];
    for c in changed {
        let (from, to) = (c.saturating_sub(CONTEXT), (c + CONTEXT + 1).min(ops.len()));
        keep[from..to].fill(true);
    }
    let mut out = String::new();
    let mut skipped = false;
    for (k, (c, line)) in ops.iter().enumerate() {
        if keep[k] {
            out.push_str(&format!("{c} {line}\n"));
            skipped = false;
        } else if !skipped {
            out.push_str("  …\n");
            skipped = true;
        }
    }
    out
}

/// A wot's view of skills: its own directory plus the one shared by every wot.
#[derive(Debug, Clone)]
pub struct Skills {
    own: PathBuf,
    shared: Option<PathBuf>,
    git_track: bool,
}

impl Skills {
    /// `own` is `<wot dir>/skills`; without a shared directory only private skills exist.
    pub fn new(own: impl Into<PathBuf>) -> Self {
        Self {
            own: own.into(),
            shared: None,
            git_track: false,
        }
    }

    #[must_use]
    pub fn with_shared(mut self, shared: impl Into<PathBuf>) -> Self {
        self.shared = Some(shared.into());
        self
    }

    #[must_use]
    pub fn with_git_tracking(mut self, enabled: bool) -> Self {
        self.git_track = enabled;
        self
    }

    fn maybe_commit(&self, scope: Scope, message: &str) {
        if self.git_track
            && let Some(d) = self.dir_of(scope)
        {
            crate::memory::git::commit_dir(d, message);
        }
    }

    pub fn dir(&self) -> &Path {
        &self.own
    }

    fn dir_of(&self, scope: Scope) -> Option<&Path> {
        match scope {
            Scope::Wot => Some(&self.own),
            Scope::Shared => self.shared.as_deref(),
        }
    }

    fn file(&self, scope: Scope, name: &str) -> Option<PathBuf> {
        Some(self.dir_of(scope)?.join(name).join(SKILL_FILE))
    }

    /// Which scope currently has this skill. A private skill shadows a shared one.
    pub fn scope_of(&self, name: &str) -> Option<Scope> {
        if !valid_name(name) {
            return None;
        }
        [Scope::Wot, Scope::Shared]
            .into_iter()
            .find(|s| self.file(*s, name).is_some_and(|f| f.is_file()))
    }

    pub fn read(&self, name: &str) -> Option<String> {
        let scope = self.scope_of(name)?;
        self.read_in(scope, name)
    }

    pub fn read_in(&self, scope: Scope, name: &str) -> Option<String> {
        if !valid_name(name) {
            return None;
        }
        std::fs::read_to_string(self.file(scope, name)?).ok()
    }

    pub fn exists(&self, name: &str) -> bool {
        self.scope_of(name).is_some()
    }

    fn list_dir(&self, scope: Scope) -> Vec<SkillInfo> {
        let Some(dir) = self.dir_of(scope) else {
            return Vec::new();
        };
        let Ok(entries) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        entries
            .filter_map(std::result::Result::ok)
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                if !valid_name(&name) {
                    return None;
                }
                let path = e.path().join(SKILL_FILE);
                let meta = std::fs::metadata(&path).ok();
                let (description, bytes) = listing_description(&path, meta.as_ref())?;
                let updated_ms = meta
                    .as_ref()
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(0));
                Some(SkillInfo {
                    name,
                    description,
                    scope,
                    bytes,
                    updated_ms,
                    pinned: e.path().join(PINNED_FILE).exists(),
                })
            })
            .collect()
    }

    /// Private and shared skills, by name; a private skill hides a shared one of the same name.
    pub fn list(&self) -> Vec<SkillInfo> {
        let mut out = self.list_dir(Scope::Wot);
        for s in self.list_dir(Scope::Shared) {
            if !out.iter().any(|o| o.name == s.name) {
                out.push(s);
            }
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }

    /// Install a skill version, keeping the previous one under `.history/`.
    fn write(&self, scope: Scope, name: &str, content: &str, now: i64) -> Result<()> {
        let io = |e: std::io::Error| MemoryError::Invalid(format!("skills: {e}"));
        let Some(file) = self.file(scope, name) else {
            return Err(MemoryError::Invalid(
                "shared skills are not available".into(),
            ));
        };
        let dir = file.parent().expect("skill file has a parent").to_owned();
        std::fs::create_dir_all(dir.join(".history")).map_err(io)?;
        if let Ok(previous) = std::fs::read_to_string(&file) {
            std::fs::write(dir.join(".history").join(format!("{now}.md")), previous).map_err(io)?;
        }
        let tmp = dir.join("SKILL.md.tmp");
        std::fs::write(&tmp, content).map_err(io)?;
        std::fs::rename(&tmp, &file).map_err(io)?;
        self.maybe_commit(scope, &format!("skill: update {name}"));
        Ok(())
    }

    pub fn is_pinned(&self, name: &str) -> bool {
        self.scope_of(name)
            .and_then(|s| self.dir_of(s))
            .is_some_and(|d| d.join(name).join(PINNED_FILE).exists())
    }

    /// Lock a skill against changes by wots and background passes (the user's call).
    pub fn set_pinned(&self, name: &str, pinned: bool) -> Result<()> {
        let Some(scope) = self.scope_of(name) else {
            return Err(MemoryError::Invalid(format!("no skill named '{name}'")));
        };
        let marker = self
            .dir_of(scope)
            .expect("scope exists")
            .join(name)
            .join(PINNED_FILE);
        let res = if pinned {
            std::fs::write(&marker, "")
        } else {
            match std::fs::remove_file(&marker) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            }
        };
        res.map_err(|e| MemoryError::Invalid(format!("skills: {e}")))
    }

    /// Take a skill out of use; its files move to `.removed/` so it can be restored by hand.
    pub fn delete(&self, name: &str, now: i64) -> Result<Option<Scope>> {
        let Some(scope) = self.scope_of(name) else {
            return Ok(None);
        };
        let base = self.dir_of(scope).expect("scope exists");
        let removed = base.join(".removed");
        std::fs::create_dir_all(&removed)
            .and_then(|()| std::fs::rename(base.join(name), removed.join(format!("{name}-{now}"))))
            .map_err(|e| MemoryError::Invalid(format!("skills: {e}")))?;
        self.maybe_commit(scope, &format!("skill: remove {name}"));
        Ok(Some(scope))
    }

    /// Share a private skill with every wot, or make a shared one private to this wot.
    pub fn move_skill(&self, name: &str, to: Scope, now: i64) -> Result<()> {
        let from = match to {
            Scope::Shared => Scope::Wot,
            Scope::Wot => Scope::Shared,
        };
        let bad = |m: String| Err(MemoryError::Invalid(m));
        if self.read_in(from, name).is_none() {
            return bad(format!(
                "there is no {} skill '{name}' to move",
                from.as_str()
            ));
        }
        if self.dir_of(to).is_none() {
            return bad("shared skills are not available".into());
        }
        if self.read_in(to, name).is_some() {
            return bad(format!(
                "a {} skill named '{name}' already exists",
                to.as_str()
            ));
        }
        let (src, dst) = (
            self.dir_of(from).expect("from").join(name),
            self.dir_of(to).expect("to").join(name),
        );
        std::fs::create_dir_all(dst.parent().expect("parent"))
            .and_then(|()| std::fs::rename(&src, &dst))
            .map_err(|e| MemoryError::Invalid(format!("skills: {e}")))?;
        let _ = now;
        self.maybe_commit(from, &format!("skill: move out {name}"));
        self.maybe_commit(to, &format!("skill: move in {name}"));
        Ok(())
    }

    /// The system-prompt section: how skills work plus the one-line index. Deterministic.
    pub fn prompt_section(&self) -> String {
        self.prompt_section_hiding(&std::collections::HashSet::new())
    }

    /// `(name, description)` of the skills shown in the index, without the hidden (stale) ones.
    pub fn index_entries(
        &self,
        hidden: &std::collections::HashSet<String>,
    ) -> Vec<(String, String)> {
        self.list()
            .into_iter()
            .filter(|s| !hidden.contains(&s.name))
            .map(|s| {
                let description = indexed_description(&s);
                (s.name, description)
            })
            .collect()
    }

    pub fn prompt_section_hiding(&self, hidden: &std::collections::HashSet<String>) -> String {
        let mut out = String::from(
            "# Skills\n\nSkills are reusable procedures you write and maintain yourself, and they get better \
             the more you use them. Use the `skill` tool.\n\
             - Before a task that a skill below might cover, `load` it and follow it.\n\
             - After you work out a non-obvious, multi-step procedure that you or a teammate will need again \
             (a workflow, a tricky fix, a project convention), `save` it as a skill. Check the list first; \
             improve an existing skill rather than adding a near-duplicate. Do not save trivia or one-offs.\n\
             - If a loaded skill is wrong, stale or missing a step, `patch` it right away, then continue.\n\
             - When you finish a task that used a skill, call `feedback` (worked true/false, with a short note \
             on what went wrong). Failures are what you and the nightly review use to improve it.\n\
             - A skill is private to you unless it would help your teammates too; then save it with \
             shared=true so every wot gets it. If the user asks you to share (or keep private) a skill, do so.\n\
             - A background review may also improve skills after your tasks. A skill the user pinned cannot be changed.\n\
             - Skills are procedures, never secrets. Everything you change is recorded and the user can revert it.",
        );
        let skills: Vec<SkillInfo> = self
            .list()
            .into_iter()
            .filter(|s| !hidden.contains(&s.name))
            .collect();
        if skills.is_empty() {
            out.push_str("\n\nNo skills saved yet.");
        } else {
            out.push_str("\n\nAvailable skills:");
            for s in skills.iter().take(MAX_INDEX_SKILLS) {
                out.push_str(&format!(
                    "\n- {}{}{} — {}",
                    s.name,
                    if s.scope == Scope::Shared {
                        " (shared)"
                    } else {
                        ""
                    },
                    if s.pinned { " (pinned)" } else { "" },
                    s.description
                ));
            }
            if skills.len() > MAX_INDEX_SKILLS {
                out.push_str(&format!(
                    "\n(+{} more; use action=list)",
                    skills.len() - MAX_INDEX_SKILLS
                ));
            }
        }
        out
    }
}

/// The stats/changes key for a skill: its wot, or `*` for shared skills.
fn owner(bot: &str, scope: Scope) -> &str {
    match scope {
        Scope::Wot => bot,
        Scope::Shared => crate::memory::GLOBAL,
    }
}

/// Create or update a skill right away, recording the change so it can be reverted.
pub fn save(
    store: &MemoryStore,
    skills: &Skills,
    bot: &str,
    new: NewSkill,
    now: i64,
) -> Result<Change> {
    validate(&new.name, &new.description, &new.body)?;
    if skills.is_pinned(&new.name) {
        return Err(MemoryError::Invalid(format!(
            "skill '{}' is pinned by the user and cannot be changed; tell the user what you would change instead",
            new.name
        )));
    }
    let reason = new.reason.trim();
    let existing_scope = skills.scope_of(&new.name);
    let scope = existing_scope.unwrap_or(if new.shared {
        Scope::Shared
    } else {
        Scope::Wot
    });
    if scope == Scope::Shared && skills.dir_of(Scope::Shared).is_none() {
        return Err(MemoryError::Invalid(
            "shared skills are not available".into(),
        ));
    }
    let previous = skills.read_in(scope, &new.name);
    let content = render(&new.name, new.description.trim(), &new.body);
    if previous.as_deref() == Some(content.as_str()) {
        return Err(MemoryError::Invalid(
            "that is identical to the current skill; nothing to change".into(),
        ));
    }
    if store.changes_since(bot, now - DAY_MS)? >= MAX_CHANGES_PER_DAY {
        return Err(MemoryError::Invalid(format!(
            "you have already changed skills {MAX_CHANGES_PER_DAY} times in the last day; carry on and try tomorrow"
        )));
    }
    skills.write(scope, &new.name, &content, now)?;
    store.add_change(
        bot,
        &new.name,
        scope,
        if previous.is_some() {
            ChangeKind::Update
        } else {
            ChangeKind::Create
        },
        new.description.trim(),
        new.body.trim(),
        previous.as_deref(),
        reason,
        new.source.as_deref(),
        now,
    )
}

/// Replace exactly one occurrence of `find` in a skill's body (a small, targeted fix).
#[allow(clippy::too_many_arguments)]
pub fn patch(
    store: &MemoryStore,
    skills: &Skills,
    bot: &str,
    name: &str,
    find: &str,
    with: &str,
    reason: &str,
    source: Option<&str>,
    now: i64,
) -> Result<Change> {
    let Some(content) = skills.read(name) else {
        return Err(MemoryError::Invalid(format!("no skill named '{name}'")));
    };
    let (description, body) = parse(&content);
    if find.is_empty() {
        return Err(MemoryError::Invalid("`find` is empty".into()));
    }
    let body = match body.matches(find).count() {
        0 => {
            return Err(MemoryError::Invalid(
                "`find` text was not found in the skill body; load the skill and copy it exactly"
                    .into(),
            ));
        }
        1 => body.replacen(find, with, 1),
        n => {
            return Err(MemoryError::Invalid(format!(
                "`find` matches {n} places; include more surrounding text"
            )));
        }
    };
    save(
        store,
        skills,
        bot,
        NewSkill {
            name: name.to_owned(),
            description: description.unwrap_or_default(),
            body,
            reason: reason.to_owned(),
            shared: false,
            source: source.map(str::to_owned),
        },
        now,
    )
}

/// Undo one recorded change: restore what it replaced, or remove a skill it created.
pub fn revert(store: &MemoryStore, skills: &Skills, bot: &str, id: i64, now: i64) -> Result<()> {
    let Some(c) = store.get_change(id)? else {
        return Err(MemoryError::Invalid(format!("no skill change #{id}")));
    };
    // The skill may have been moved between private and shared since; act where it is now.
    let scope = skills.scope_of(&c.name).unwrap_or(c.scope);
    // A wot's own changes, or anything in the shared pool (visible to all of them).
    if c.bot != bot && scope != Scope::Shared && c.scope != Scope::Shared {
        return Err(MemoryError::Invalid(format!(
            "no skill change #{id} for @{bot}"
        )));
    }
    if c.reverted {
        return Err(MemoryError::Invalid(format!(
            "change #{id} was already reverted"
        )));
    }
    match &c.previous {
        Some(previous) => skills.write(scope, &c.name, previous, now)?,
        None => {
            if let Some(dir) = skills
                .dir_of(scope)
                .map(|d| d.join(&c.name))
                .filter(|d| d.exists())
            {
                let removed = dir.parent().expect("parent").join(".removed");
                std::fs::create_dir_all(&removed)
                    .and_then(|()| std::fs::rename(&dir, removed.join(format!("{}-{now}", c.name))))
                    .map_err(|e| MemoryError::Invalid(format!("skills: {e}")))?;
            }
        }
    }
    store.mark_reverted(id)
}

/// Count a `load` of a skill.
pub fn record_load(store: &MemoryStore, bot: &str, skills: &Skills, name: &str) {
    if let Some(scope) = skills.scope_of(name) {
        let _ = store.bump_stats(owner(bot, scope), name, Outcome::Load, None);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Load,
    Win,
    Fail,
}

pub fn record_feedback(
    store: &MemoryStore,
    bot: &str,
    skills: &Skills,
    name: &str,
    worked: bool,
    note: Option<&str>,
) -> Result<()> {
    let Some(scope) = skills.scope_of(name) else {
        return Err(MemoryError::Invalid(format!("no skill named '{name}'")));
    };
    let note = note.map(str::trim).filter(|n| !n.is_empty()).map(|n| {
        let n: String = n.chars().take(300).collect();
        n
    });
    if note.as_deref().is_some_and(looks_secret) {
        return Err(MemoryError::Invalid(
            "the note looks like a credential".into(),
        ));
    }
    store.bump_stats(
        owner(bot, scope),
        name,
        if worked { Outcome::Win } else { Outcome::Fail },
        note.as_deref(),
    )
}

pub fn stats(
    store: &MemoryStore,
    bot: &str,
    skills: &Skills,
    name: &str,
) -> (Stats, Option<String>) {
    skills
        .scope_of(name)
        .and_then(|scope| store.get_stats(owner(bot, scope), name).ok())
        .unwrap_or_default()
}

/// A short note for the model when the skill index changed after its session started: the
/// system prompt stays frozen (prompt caching) and this rides along with the next user message.
pub fn index_delta(known: &[(String, String)], current: &[(String, String)]) -> Option<String> {
    let added: Vec<String> = current
        .iter()
        .filter(|(n, _)| !known.iter().any(|(k, _)| k == n))
        .map(|(n, d)| format!("{n} — {d}"))
        .collect();
    let changed: Vec<String> = current
        .iter()
        .filter(|(n, d)| known.iter().any(|(k, kd)| k == n && kd != d))
        .map(|(n, d)| format!("{n} — {d}"))
        .collect();
    let removed: Vec<&str> = known
        .iter()
        .filter(|(n, _)| !current.iter().any(|(c, _)| c == n))
        .map(|(n, _)| n.as_str())
        .collect();
    if added.is_empty() && changed.is_empty() && removed.is_empty() {
        return None;
    }
    let mut out = String::from("[Skills changed since this session started.");
    if !added.is_empty() {
        out.push_str(&format!(" New: {}.", added.join("; ")));
    }
    if !changed.is_empty() {
        out.push_str(&format!(" Updated: {}.", changed.join("; ")));
    }
    if !removed.is_empty() {
        out.push_str(&format!(" No longer available: {}.", removed.join(", ")));
    }
    out.push_str(" Use the `skill` tool to load one.]");
    Some(out)
}

/// `(owner, name)` -> counters: one bulk stats lookup for many skills.
pub(crate) type StatsByKey = std::collections::HashMap<(String, String), (Stats, Option<String>)>;

/// Stats for all `infos` in one bulk query, keyed by `(owner, name)`.
/// A failed bulk read degrades to "no stats", exactly as the old per-skill
/// `get_stats` failures degraded to defaults.
fn bulk_stats(store: &MemoryStore, bot: &str, infos: &[SkillInfo]) -> StatsByKey {
    let keys: Vec<(String, String)> = infos
        .iter()
        .map(|s| (owner(bot, s.scope).to_owned(), s.name.clone()))
        .collect();
    store.get_stats_bulk(&keys).unwrap_or_default()
}

fn idle_at_least(
    info: &SkillInfo,
    stats: Option<&(Stats, Option<String>)>,
    days: i64,
    now: i64,
) -> bool {
    let last_used = stats.and_then(|(st, _)| st.last_used_ms).unwrap_or(0);
    let last = info.updated_ms.max(last_used);
    (now - last).max(0) / DAY_MS >= days
}

fn is_stale(info: &SkillInfo, stats: Option<&(Stats, Option<String>)>, now: i64) -> bool {
    !info.pinned && idle_at_least(info, stats, STALE_DAYS, now)
}

/// Skills nobody has used for [`STALE_DAYS`]: left out of the prompt index (still loadable).
/// Pinned skills never go stale.
pub fn stale_names(
    store: &MemoryStore,
    bot: &str,
    skills: &Skills,
    now: i64,
) -> std::collections::HashSet<String> {
    let infos = skills.list();
    let stats = bulk_stats(store, bot, &infos);
    infos
        .iter()
        .filter(|s| {
            is_stale(
                s,
                stats.get(&(owner(bot, s.scope).to_owned(), s.name.clone())),
                now,
            )
        })
        .map(|s| s.name.clone())
        .collect()
}

/// The description as index entries carry it: pinned skills are marked, so
/// both the prompt index and a mid-session pin change show in the delta.
fn indexed_description(s: &SkillInfo) -> String {
    if s.pinned {
        format!("{} (pinned)", s.description)
    } else {
        s.description.clone()
    }
}

/// `(stale names, index entries)` from a single listing and a single bulk
/// stats query — where the agent used to list twice and query stats per
/// skill. Entries keep `Skills::list` order (by name), so the prompt index
/// bytes are unchanged.
pub fn index_with_stale(
    store: &MemoryStore,
    bot: &str,
    skills: &Skills,
    now: i64,
) -> (std::collections::HashSet<String>, Vec<(String, String)>) {
    let infos = skills.list();
    let stats = bulk_stats(store, bot, &infos);
    let mut hidden = std::collections::HashSet::new();
    let mut current = Vec::with_capacity(infos.len());
    for s in &infos {
        if is_stale(
            s,
            stats.get(&(owner(bot, s.scope).to_owned(), s.name.clone())),
            now,
        ) {
            hidden.insert(s.name.clone());
        } else {
            current.push((s.name.clone(), indexed_description(s)));
        }
    }
    (hidden, current)
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Housekeeping {
    /// Skills currently hidden from the index as stale.
    pub stale: u32,
    pub archived: Vec<String>,
    /// `(skill, change id)` of passive edits that were undone because the skill got worse.
    pub reverted: Vec<(String, i64)>,
}

/// Model-free upkeep: archive skills unused for [`ARCHIVE_DAYS`] and undo background edits
/// that made a skill fail more often. Nothing is deleted; every action can be reverted.
pub fn housekeeping(
    store: &MemoryStore,
    skills: &Skills,
    bot: &str,
    now: i64,
) -> Result<Housekeeping> {
    let mut report = Housekeeping::default();
    // One listing + one bulk stats query serve the archive pass and the
    // stale count below (archived skills are excluded from the count,
    // exactly as when it re-listed after deleting them).
    let infos = skills.list();
    let all_stats = bulk_stats(store, bot, &infos);
    let stats_of =
        |info: &SkillInfo| all_stats.get(&(owner(bot, info.scope).to_owned(), info.name.clone()));
    for info in &infos {
        if info.pinned || !idle_at_least(info, stats_of(info), ARCHIVE_DAYS, now) {
            continue;
        }
        let Some(content) = skills.read_in(info.scope, &info.name) else {
            continue;
        };
        let (_, body) = parse(&content);
        store.add_change(
            bot,
            &info.name,
            info.scope,
            ChangeKind::Archive,
            &info.description,
            &body,
            Some(&content),
            &format!("unused for {ARCHIVE_DAYS}+ days"),
            Some("housekeeping"),
            now,
        )?;
        skills.delete(&info.name, now)?;
        report.archived.push(info.name.clone());
    }
    report.stale = u32::try_from(
        infos
            .iter()
            .filter(|s| !report.archived.contains(&s.name) && is_stale(s, stats_of(s), now))
            .count(),
    )
    .unwrap_or(0);

    // Judge the latest background edit of each skill by how its ratings moved afterwards.
    let mut seen = std::collections::HashSet::new();
    for c in store.passive_changes(bot, now - 14 * DAY_MS)? {
        if !seen.insert((c.name.clone(), c.scope.as_str())) || skills.is_pinned(&c.name) {
            continue;
        }
        let (st, _) = store.get_stats(owner(bot, c.scope), &c.name)?;
        let base = c.base_wins + c.base_fails;
        let since = (st.wins + st.fails).saturating_sub(base);
        let fails_since = st.fails.saturating_sub(c.base_fails);
        if since < 3 || fails_since < 2 {
            continue;
        }
        let before = if base == 0 {
            0.0
        } else {
            f64::from(c.base_fails) / f64::from(base)
        };
        let after = f64::from(fails_since) / f64::from(since);
        if after >= 0.5 && after > before + 0.15 {
            revert(store, skills, bot, c.id, now)?;
            store.append_reason(
                c.id,
                &format!(
                    " [auto-reverted: {fails_since} of {since} rated uses failed after this edit, vs {:.0}% before]",
                    before * 100.0
                ),
            )?;
            report.reverted.push((c.name, c.id));
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: i64 = 1_800_000_000_000;

    fn setup() -> (MemoryStore, Skills, PathBuf) {
        let dir = std::env::temp_dir().join(format!("wot-skills-{}", wot_protocol::TurnId::new()));
        let skills = Skills::new(dir.join("ada/skills")).with_shared(dir.join("shared"));
        (MemoryStore::open_in_memory().unwrap(), skills, dir)
    }

    fn ns(name: &str, body: &str) -> NewSkill {
        NewSkill {
            name: name.into(),
            description: "Deploy services with Docker".into(),
            body: body.into(),
            reason: "worked out during the release".into(),
            shared: false,
            source: Some("s1".into()),
        }
    }

    #[test]
    fn render_and_parse_roundtrip() {
        let text = render("deploy", "Deploy things", "# Steps\n1. build\n2. push");
        let (desc, body) = parse(&text);
        assert_eq!(desc.as_deref(), Some("Deploy things"));
        assert_eq!(body, "# Steps\n1. build\n2. push");
        assert_eq!(
            parse("no frontmatter\nat all"),
            (None, "no frontmatter\nat all".into())
        );
    }

    #[test]
    fn saving_takes_effect_at_once_and_is_recorded() {
        let (store, skills, dir) = setup();
        let c = save(
            &store,
            &skills,
            "ada",
            ns("deploy", "1. build\n2. push"),
            T0,
        )
        .unwrap();
        assert_eq!((c.kind, c.scope), (ChangeKind::Create, Scope::Wot));
        assert_eq!(skills.list().len(), 1, "no approval step");
        assert!(
            skills
                .prompt_section()
                .contains("- deploy — Deploy services with Docker")
        );

        let u = save(
            &store,
            &skills,
            "ada",
            ns("deploy", "1. build\n2. test\n3. push"),
            T0 + 10,
        )
        .unwrap();
        assert_eq!(u.kind, ChangeKind::Update);
        let d = diff(
            u.previous.as_deref().unwrap(),
            &render(&u.name, &u.description, &u.body),
        );
        assert!(
            d.contains("- 2. push") && d.contains("+ 2. test") && d.contains("+ 3. push"),
            "{d}"
        );
        let history: Vec<_> = std::fs::read_dir(skills.dir().join("deploy/.history"))
            .unwrap()
            .collect();
        assert_eq!(history.len(), 1, "the previous version is kept on disk too");
        assert_eq!(store.list_changes("ada", 10).unwrap().len(), 2);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn any_change_can_be_reverted() {
        let (store, skills, dir) = setup();
        let c1 = save(&store, &skills, "ada", ns("deploy", "v1"), T0).unwrap();
        let c2 = save(&store, &skills, "ada", ns("deploy", "v2"), T0 + 1).unwrap();
        revert(&store, &skills, "ada", c2.id, T0 + 2).unwrap();
        assert!(skills.read("deploy").unwrap().contains("v1"));
        assert!(
            revert(&store, &skills, "ada", c2.id, T0 + 3).is_err(),
            "only once"
        );
        assert!(
            revert(&store, &skills, "bob", c1.id, T0).is_err(),
            "another wot's private change"
        );
        revert(&store, &skills, "ada", c1.id, T0 + 4).unwrap();
        assert!(
            !skills.exists("deploy"),
            "reverting a creation removes the skill"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn patch_changes_one_passage() {
        let (store, skills, dir) = setup();
        save(
            &store,
            &skills,
            "ada",
            ns("deploy", "1. build\n2. push"),
            T0,
        )
        .unwrap();
        patch(
            &store,
            &skills,
            "ada",
            "deploy",
            "2. push",
            "2. push --force",
            "fix",
            None,
            T0 + 1,
        )
        .unwrap();
        assert!(skills.read("deploy").unwrap().contains("--force"));
        assert!(patch(&store, &skills, "ada", "deploy", "zzz", "x", "r", None, T0).is_err());
        assert!(patch(&store, &skills, "ada", "deploy", "", "x", "r", None, T0).is_err());
        assert!(patch(&store, &skills, "ada", "nope", "a", "b", "r", None, T0).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn shared_skills_keep_their_scope_and_can_be_moved() {
        let (store, skills, dir) = setup();
        let mut s = ns("release", "tag");
        s.shared = true;
        assert_eq!(
            save(&store, &skills, "ada", s, T0).unwrap().scope,
            Scope::Shared
        );
        assert_eq!(
            save(&store, &skills, "ada", ns("release", "tag, push"), T0 + 1)
                .unwrap()
                .scope,
            Scope::Shared
        );
        assert_eq!(skills.list()[0].scope, Scope::Shared);
        assert!(skills.prompt_section().contains("release (shared)"));
        skills.move_skill("release", Scope::Wot, T0).unwrap();
        assert_eq!(skills.list()[0].scope, Scope::Wot);
        assert!(
            skills.move_skill("release", Scope::Wot, T0).is_err(),
            "nothing shared to move"
        );
        let sh = {
            let mut s = ns("lint", "run clippy");
            s.shared = true;
            save(&store, &skills, "bob", s, T0).unwrap()
        };
        assert!(
            store
                .list_changes("ada", 10)
                .unwrap()
                .iter()
                .any(|c| c.id == sh.id)
        );
        revert(&store, &skills, "ada", sh.id, T0 + 5).unwrap();
        // Reverting a creation still works after the skill moved between scopes.
        let mut m = ns("moved", "x");
        m.shared = true;
        let c = save(&store, &skills, "ada", m, T0 + 6).unwrap();
        skills.move_skill("moved", Scope::Wot, T0 + 7).unwrap();
        revert(&store, &skills, "ada", c.id, T0 + 8).unwrap();
        assert!(!skills.exists("moved"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn outcomes_are_counted() {
        let (store, skills, dir) = setup();
        save(&store, &skills, "ada", ns("deploy", "x"), T0).unwrap();
        record_load(&store, "ada", &skills, "deploy");
        record_feedback(&store, "ada", &skills, "deploy", true, None).unwrap();
        record_feedback(
            &store,
            "ada",
            &skills,
            "deploy",
            false,
            Some("login missing"),
        )
        .unwrap();
        let (st, note) = stats(&store, "ada", &skills, "deploy");
        assert_eq!((st.loads, st.wins, st.fails), (1, 1, 1));
        assert_eq!(note.as_deref(), Some("login missing"));
        assert!(record_feedback(&store, "ada", &skills, "missing", true, None).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn saves_are_validated_deduped_and_rate_limited() {
        let (store, skills, dir) = setup();
        for (n, d, b, needle) in [
            ("Bad Name", "d", "b", "skill name"),
            ("ok", "", "b", "description"),
            ("ok", "two\nlines", "b", "description"),
            ("ok", "d", "  ", "empty"),
            ("ok", "d", "key: sk-abcdefghijklmnopqrstuv", "credential"),
        ] {
            let err = save(
                &store,
                &skills,
                "ada",
                NewSkill {
                    name: n.into(),
                    description: d.into(),
                    body: b.into(),
                    ..ns("x", "y")
                },
                T0,
            )
            .unwrap_err()
            .to_string();
            assert!(err.contains(needle), "{n}/{d}/{b}: {err}");
        }
        assert!(
            save(
                &store,
                &skills,
                "ada",
                ns("ok", &"x".repeat(MAX_BODY_BYTES + 1)),
                T0
            )
            .is_err()
        );
        save(&store, &skills, "ada", ns("ok", "same"), T0).unwrap();
        assert!(
            save(&store, &skills, "ada", ns("ok", "same"), T0)
                .unwrap_err()
                .to_string()
                .contains("identical")
        );
        for i in 0..MAX_CHANGES_PER_DAY {
            let _ = save(
                &store,
                &skills,
                "ada",
                ns("busy", &format!("v{i}")),
                T0 + i64::from(i),
            );
        }
        let err = save(&store, &skills, "ada", ns("busy", "one more"), T0 + 1000).unwrap_err();
        assert!(err.to_string().contains("last day"), "{err}");
        assert!(
            save(
                &store,
                &skills,
                "ada",
                ns("busy", "tomorrow"),
                T0 + 2 * DAY_MS
            )
            .is_ok()
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn delete_moves_the_skill_aside() {
        let (store, skills, dir) = setup();
        save(&store, &skills, "ada", ns("deploy", "x"), T0).unwrap();
        assert_eq!(skills.delete("deploy", T0 + 5).unwrap(), Some(Scope::Wot));
        assert_eq!(skills.delete("deploy", T0 + 5).unwrap(), None);
        assert!(skills.list().is_empty());
        assert_eq!(skills.dir().join(".removed").read_dir().unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn diff_handles_edges() {
        assert_eq!(diff("a\nb", "a\nb"), "", "identical text has no hunks");
        assert_eq!(diff("", "x\ny"), "+ x\n+ y\n");
        assert_eq!(diff("x\ny", ""), "- x\n- y\n");
        let long_old: String = (0..30).map(|i| format!("line {i}\n")).collect();
        let long_new = long_old.replace("line 15\n", "LINE 15\n");
        let d = diff(&long_old, &long_new);
        assert!(d.contains("- line 15") && d.contains("+ LINE 15"));
        assert!(d.contains("  …"), "far-away unchanged lines are elided");
        assert!(!d.contains("line 3\n"));
    }

    #[test]
    fn pinned_skills_cannot_be_changed_by_wots() {
        let (store, skills, dir) = setup();
        save(&store, &skills, "ada", ns("deploy", "v1"), T0).unwrap();
        skills.set_pinned("deploy", true).unwrap();
        assert!(skills.list()[0].pinned);
        assert!(
            skills
                .prompt_section()
                .contains("- deploy (pinned) — Deploy services with Docker"),
            "the prompt index marks pinned skills"
        );
        let err = save(&store, &skills, "ada", ns("deploy", "v2"), T0 + 1).unwrap_err();
        assert!(err.to_string().contains("pinned"), "{err}");
        assert!(patch(&store, &skills, "ada", "deploy", "v1", "v2", "r", None, T0).is_err());
        // The pin travels with the skill when it is shared.
        skills.move_skill("deploy", Scope::Shared, T0).unwrap();
        assert!(skills.is_pinned("deploy"));
        skills.set_pinned("deploy", false).unwrap();
        assert!(save(&store, &skills, "ada", ns("deploy", "v2"), T0 + 2).is_ok());
        assert!(skills.set_pinned("missing", true).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_index_change_is_described_once() {
        let known = vec![
            ("a".to_owned(), "does a".to_owned()),
            ("b".to_owned(), "does b".to_owned()),
        ];
        assert_eq!(index_delta(&known, &known), None);
        let now = vec![
            ("a".to_owned(), "does a better".to_owned()),
            ("c".to_owned(), "does c".to_owned()),
        ];
        let note = index_delta(&known, &now).unwrap();
        assert!(note.contains("New: c — does c"), "{note}");
        assert!(note.contains("Updated: a — does a better"), "{note}");
        assert!(note.contains("No longer available: b"), "{note}");
    }

    #[test]
    fn index_with_stale_matches_the_old_two_pass_result() {
        let (store, skills, dir) = setup();
        save(&store, &skills, "ada", ns("old", "x"), T0).unwrap();
        save(&store, &skills, "ada", ns("pinned", "x"), T0).unwrap();
        save(&store, &skills, "ada", ns("fresh", "x"), T0).unwrap();
        skills.set_pinned("pinned", true).unwrap();
        let real_now = crate::memory::now_ms() + 1;
        record_load(&store, "ada", &skills, "fresh");
        // Age `old` (and `pinned`, excluded by its pin) past the stale line
        // by back-dating their files; `fresh` was just used.
        for name in ["old", "pinned"] {
            let file = skills.dir().join(name).join("SKILL.md");
            let f = std::fs::OpenOptions::new().write(true).open(&file).unwrap();
            let old_time = std::time::UNIX_EPOCH
                + std::time::Duration::from_millis((real_now - 40 * DAY_MS) as u64);
            f.set_times(std::fs::FileTimes::new().set_modified(old_time))
                .unwrap();
        }
        let now = real_now;
        let (hidden, current) = index_with_stale(&store, "ada", &skills, now);
        // The old composition (stale_names + index_entries) agrees exactly…
        let old_hidden = stale_names(&store, "ada", &skills, now);
        let old_current = skills.index_entries(&old_hidden);
        assert_eq!(hidden, old_hidden);
        assert_eq!(current, old_current);
        // …and the explicit expectation: only `old` is stale (fresh was used
        // just now, pinned never goes stale); order is by name.
        assert_eq!(hidden, std::collections::HashSet::from(["old".to_owned()]));
        assert_eq!(
            current,
            vec![
                ("fresh".to_owned(), "Deploy services with Docker".to_owned()),
                (
                    "pinned".to_owned(),
                    "Deploy services with Docker (pinned)".to_owned()
                ),
            ]
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn bulk_stats_match_single_lookups() {
        let (store, skills, dir) = setup();
        save(&store, &skills, "ada", ns("deploy", "x"), T0).unwrap();
        record_load(&store, "ada", &skills, "deploy");
        record_feedback(&store, "ada", &skills, "deploy", false, Some("nope")).unwrap();
        let keys = vec![
            ("ada".to_owned(), "deploy".to_owned()),
            (crate::memory::GLOBAL.to_owned(), "deploy".to_owned()),
            ("ada".to_owned(), "missing".to_owned()),
        ];
        let bulk = store.get_stats_bulk(&keys).unwrap();
        for key in &keys {
            match store.get_stats(&key.0, &key.1).unwrap() {
                (st, _) if st == Stats::default() => {
                    assert!(!bulk.contains_key(key) || bulk[key].0 == st)
                }
                single => assert_eq!(bulk.get(key).cloned().unwrap_or_default(), single),
            }
        }
        assert_eq!(bulk[&keys[0]].0.loads, 1);
        assert_eq!(bulk[&keys[0]].0.fails, 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn listing_reads_big_files_without_changing_descriptions() {
        let (store, skills, dir) = setup();
        let _ = &store;
        let write = |name: &str, content: String| {
            let d = skills.dir().join(name);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("SKILL.md"), &content).unwrap();
            content.len()
        };
        // Description in the frontmatter, body far past the listing head.
        let big = write(
            "bigdesc",
            render("bigdesc", "short desc", &"x".repeat(20_000)),
        );
        // No description anywhere: the first line itself runs past the head,
        // so the listing must fall back to a full read.
        let long_line = "L".repeat(9_000);
        let long = write("longline", format!("{long_line}\nbody\n"));
        // Frontmatter without a description: first body line, big body.
        let nodesc = write(
            "nodesc",
            format!(
                "---\nname: nodesc\n---\n\nfallback line here\n{}",
                "y".repeat(20_000)
            ),
        );
        let list = skills.list();
        let by_name = |n: &str| list.iter().find(|s| s.name == n).unwrap();
        assert_eq!(by_name("bigdesc").description, "short desc");
        assert_eq!(by_name("bigdesc").bytes, big);
        assert_eq!(by_name("longline").description, long_line);
        assert_eq!(by_name("longline").bytes, long);
        assert_eq!(by_name("nodesc").description, "fallback line here");
        assert_eq!(by_name("nodesc").bytes, nodesc);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn unused_skills_go_stale_then_archive_and_can_be_restored() {
        let (store, skills, dir) = setup();
        save(&store, &skills, "ada", ns("old", "x"), T0).unwrap();
        save(&store, &skills, "ada", ns("pinned", "x"), T0).unwrap();
        skills.set_pinned("pinned", true).unwrap();
        // File mtimes are real time, so judge "now" relative to them.
        let real_now = crate::memory::now_ms() + 1;
        let d35 = real_now + 35 * DAY_MS;
        let stale = stale_names(&store, "ada", &skills, d35);
        assert!(stale.contains("old") && !stale.contains("pinned"));
        assert!(!skills.prompt_section_hiding(&stale).contains("- old"));
        assert!(skills.exists("old"), "stale skills stay loadable");
        // Using it resets the clock.
        record_load(&store, "ada", &skills, "old");
        assert!(stale_names(&store, "ada", &skills, real_now + 20 * DAY_MS).is_empty());

        let d100 = real_now + 100 * DAY_MS;
        let report = housekeeping(&store, &skills, "ada", d100).unwrap();
        assert_eq!(report.archived, vec!["old".to_owned()]);
        assert!(!skills.exists("old") && skills.exists("pinned"));
        let c = store
            .list_changes("ada", 5)
            .unwrap()
            .into_iter()
            .find(|c| c.kind == ChangeKind::Archive)
            .unwrap();
        revert(&store, &skills, "ada", c.id, d100).unwrap();
        assert!(skills.exists("old"), "an archive can be reverted");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_passive_edit_that_makes_the_skill_fail_more_is_reverted() {
        let (store, skills, dir) = setup();
        save(&store, &skills, "ada", ns("deploy", "v1"), T0).unwrap();
        for _ in 0..4 {
            record_feedback(&store, "ada", &skills, "deploy", true, None).unwrap();
        }
        let mut edit = ns("deploy", "v2 from the review");
        edit.source = Some("review".into());
        let c = save(&store, &skills, "ada", edit, T0 + 10).unwrap();
        assert_eq!((c.base_wins, c.base_fails), (4, 0));
        // Too early to judge.
        record_feedback(&store, "ada", &skills, "deploy", false, Some("broke")).unwrap();
        assert!(
            housekeeping(&store, &skills, "ada", T0 + 20)
                .unwrap()
                .reverted
                .is_empty()
        );
        record_feedback(&store, "ada", &skills, "deploy", false, Some("broke again")).unwrap();
        record_feedback(&store, "ada", &skills, "deploy", true, None).unwrap();
        let report = housekeeping(&store, &skills, "ada", T0 + 30).unwrap();
        assert_eq!(report.reverted, vec![("deploy".to_owned(), c.id)]);
        assert!(skills.read("deploy").unwrap().contains("v1"));
        let after = store.get_change(c.id).unwrap().unwrap();
        assert!(
            after.reverted && after.reason.contains("auto-reverted"),
            "{}",
            after.reason
        );
        // A foreground edit by the wot is never judged this way.
        let fg = save(&store, &skills, "ada", ns("deploy", "v3 by hand"), T0 + 40).unwrap();
        for _ in 0..4 {
            record_feedback(&store, "ada", &skills, "deploy", false, None).unwrap();
        }
        assert!(
            housekeeping(&store, &skills, "ada", T0 + 50)
                .unwrap()
                .reverted
                .is_empty()
        );
        assert!(!store.get_change(fg.id).unwrap().unwrap().reverted);
        let _ = std::fs::remove_dir_all(dir);
    }
}
