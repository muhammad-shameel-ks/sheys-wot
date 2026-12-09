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
}

/// What happened to a skill.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    Create,
    Update,
}

impl ChangeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ChangeKind::Create => "create",
            ChangeKind::Update => "update",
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
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stats {
    pub loads: u32,
    pub wins: u32,
    pub fails: u32,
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
}

impl Skills {
    /// `own` is `<wot dir>/skills`; without a shared directory only private skills exist.
    pub fn new(own: impl Into<PathBuf>) -> Self {
        Self {
            own: own.into(),
            shared: None,
        }
    }

    #[must_use]
    pub fn with_shared(mut self, shared: impl Into<PathBuf>) -> Self {
        self.shared = Some(shared.into());
        self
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
                let content = std::fs::read_to_string(&path).ok()?;
                let (description, body) = parse(&content);
                let description = description.unwrap_or_else(|| {
                    body.lines()
                        .find(|l| !l.trim().is_empty())
                        .unwrap_or("")
                        .trim()
                        .to_owned()
                });
                let updated_ms = std::fs::metadata(&path)
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(0));
                Some(SkillInfo {
                    name,
                    description,
                    scope,
                    bytes: content.len(),
                    updated_ms,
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
        std::fs::rename(&tmp, &file).map_err(io)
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
        Ok(())
    }

    /// The system-prompt section: how skills work plus the one-line index. Deterministic.
    pub fn prompt_section(&self) -> String {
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
             - Skills are procedures, never secrets. Everything you change is recorded and the user can revert it.",
        );
        let skills = self.list();
        if skills.is_empty() {
            out.push_str("\n\nNo skills saved yet.");
        } else {
            out.push_str("\n\nAvailable skills:");
            for s in skills.iter().take(MAX_INDEX_SKILLS) {
                out.push_str(&format!(
                    "\n- {}{} — {}",
                    s.name,
                    if s.scope == Scope::Shared {
                        " (shared)"
                    } else {
                        ""
                    },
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
}
