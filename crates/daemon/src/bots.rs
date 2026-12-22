//! Wots: each bot is a directory `<bots root>/<name>/` holding its persona
//! (`AGENTS.md` on disk) and serving as its default workspace.

use std::path::{Path, PathBuf};

use wot_protocol::BotAppearance;

/// Upper bound for one bot's persona; it is part of every request's system prompt.
pub const MAX_AGENTS_MD_BYTES: usize = 64 * 1024;
const AGENTS_FILE: &str = "AGENTS.md";
/// Longest display name, in characters.
pub const MAX_DISPLAY_NAME_CHARS: usize = 40;

/// The bot that exists out of the box (the CLI uses it).
pub const DEFAULT_BOT: &str = "default";
const DEFAULT_AGENTS_MD: &str = "# default\n\nA dependable all-around teammate for everyday tasks, writing, research, and code. Keep replies clear, direct, and easy to follow, and check your work before sharing it.\n";

#[derive(Debug, thiserror::Error)]
pub enum BotError {
    #[error("a wot name is 1-32 characters: a-z, 0-9, '-' or '_', starting with a letter or digit")]
    InvalidName,
    #[error("a wot named @{0} already exists")]
    Exists(String),
    #[error("no such wot: @{0}")]
    Missing(String),
    #[error("Persona is too large (max {} KiB)", MAX_AGENTS_MD_BYTES / 1024)]
    TooLarge,
    #[error(
        "a display name is at most {MAX_DISPLAY_NAME_CHARS} characters, without control characters"
    )]
    InvalidDisplayName,
    #[error("{0}")]
    Io(#[from] std::io::Error),
}

pub fn valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    let ok_first = chars
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    ok_first
        && name.len() <= 32
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

pub struct Bots {
    root: PathBuf,
}

impl Bots {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn dir(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn exists(&self, name: &str) -> bool {
        valid_name(name) && self.dir(name).join(AGENTS_FILE).is_file()
    }

    /// Every wot's name, sorted, without reading any `AGENTS.md` (the file
    /// only has to exist, as in [`Self::exists`]). For callers that need the
    /// roster but not the personas — the prompt's teammate list, the passive
    /// tick, the default-wot fallback.
    pub fn names(&self) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(&self.root) else {
            return Vec::new();
        };
        let mut out: Vec<String> = entries
            .filter_map(Result::ok)
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                (valid_name(&name) && e.path().join(AGENTS_FILE).is_file()).then_some(name)
            })
            .collect();
        out.sort();
        out
    }

    /// Every wot, sorted by name, with its `AGENTS.md`.
    pub fn list(&self) -> Vec<(String, String)> {
        let Ok(entries) = std::fs::read_dir(&self.root) else {
            return Vec::new();
        };
        let mut out: Vec<(String, String)> = entries
            .filter_map(Result::ok)
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                if !valid_name(&name) {
                    return None;
                }
                let md = std::fs::read_to_string(e.path().join(AGENTS_FILE)).ok()?;
                Some((name, md))
            })
            .collect();
        out.sort();
        out
    }

    pub fn agents_md(&self, name: &str) -> String {
        std::fs::read_to_string(self.dir(name).join(AGENTS_FILE)).unwrap_or_default()
    }

    pub fn create(&self, name: &str, agents_md: &str) -> Result<(), BotError> {
        if !valid_name(name) {
            return Err(BotError::InvalidName);
        }
        if agents_md.len() > MAX_AGENTS_MD_BYTES {
            return Err(BotError::TooLarge);
        }
        if self.exists(name) {
            return Err(BotError::Exists(name.to_owned()));
        }
        let dir = self.dir(name);
        std::fs::create_dir_all(&dir)?;
        write_atomic(&dir.join(AGENTS_FILE), agents_md)?;
        Ok(())
    }

    pub fn update(&self, name: &str, agents_md: &str) -> Result<(), BotError> {
        if !self.exists(name) {
            return Err(BotError::Missing(name.to_owned()));
        }
        if agents_md.len() > MAX_AGENTS_MD_BYTES {
            return Err(BotError::TooLarge);
        }
        write_atomic(&self.dir(name).join(AGENTS_FILE), agents_md)?;
        Ok(())
    }

    /// Where a wot's avatar face is kept: `<data>/appearance/<name>.json`, beside
    /// (not inside) the bots root, so the wot's own workspace tools never see it.
    pub fn appearance_dir(&self) -> PathBuf {
        self.root.with_file_name("appearance")
    }

    fn appearance_path(&self, name: &str) -> PathBuf {
        self.appearance_dir().join(format!("{name}.json"))
    }

    /// The saved face, clamped. `None` when never set or unreadable.
    pub fn appearance(&self, name: &str) -> Option<BotAppearance> {
        let text = std::fs::read_to_string(self.appearance_path(name)).ok()?;
        serde_json::from_str::<BotAppearance>(&text)
            .ok()
            .map(BotAppearance::sanitized)
    }

    /// Save (or with `None`, forget) a wot's face.
    pub fn set_appearance(
        &self,
        name: &str,
        appearance: Option<BotAppearance>,
    ) -> Result<(), BotError> {
        if !self.exists(name) {
            return Err(BotError::Missing(name.to_owned()));
        }
        let path = self.appearance_path(name);
        match appearance
            .map(BotAppearance::sanitized)
            .filter(|a| !a.is_empty())
        {
            Some(a) => {
                std::fs::create_dir_all(self.appearance_dir())?;
                let json = serde_json::to_string(&a).map_err(std::io::Error::other)?;
                write_atomic(&path, &json)?;
            }
            None => self.forget_appearance(name)?,
        }
        Ok(())
    }

    /// Delete a wot's saved face (missing is fine).
    pub fn forget_appearance(&self, name: &str) -> std::io::Result<()> {
        match std::fs::remove_file(self.appearance_path(name)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    /// Display names live beside the bots root too: `<data>/names/<id>`.
    pub fn names_dir(&self) -> PathBuf {
        self.root.with_file_name("names")
    }

    pub fn display_name(&self, name: &str) -> Option<String> {
        let text = std::fs::read_to_string(self.names_dir().join(name)).ok()?;
        (!text.is_empty()).then_some(text)
    }

    /// Save (or with `None` / blank, forget) a wot's display name.
    pub fn set_display_name(&self, name: &str, display: Option<&str>) -> Result<(), BotError> {
        if !self.exists(name) {
            return Err(BotError::Missing(name.to_owned()));
        }
        let display = display.map(str::trim).unwrap_or_default();
        if display.chars().count() > MAX_DISPLAY_NAME_CHARS || display.chars().any(char::is_control)
        {
            return Err(BotError::InvalidDisplayName);
        }
        if display.is_empty() {
            self.forget_display_name(name)?;
        } else {
            std::fs::create_dir_all(self.names_dir())?;
            write_atomic(&self.names_dir().join(name), display)?;
        }
        Ok(())
    }

    /// Delete a wot's display name (missing is fine).
    pub fn forget_display_name(&self, name: &str) -> std::io::Result<()> {
        match std::fs::remove_file(self.names_dir().join(name)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    /// Make sure the built-in `default` wot exists. Best effort.
    pub fn ensure_default(&self) {
        if !self.exists(DEFAULT_BOT)
            && let Err(e) = self.create(DEFAULT_BOT, DEFAULT_AGENTS_MD)
        {
            tracing::warn!(error = %e, "could not create the default wot");
        }
    }
}

fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

/// A message that *starts with* `@name` (a wot that `known` accepts) is addressed to that wot.
/// Returns the lowercase name and the message body with the mention (and a following `:` or `,`)
/// removed. `None` if there is no leading mention, the wot is unknown, or the body is empty.
pub fn parse_mention(text: &str, known: impl Fn(&str) -> bool) -> Option<(String, String)> {
    let (name, body) = leading_mention(text)?;
    known(&name).then_some((name, body))
}

/// A leading `@name` and its body, whether or not that wot exists. `None` if
/// there is no leading mention or the body is empty. Used to notice a message
/// addressed to a wot that does not exist (deleted, or never there) instead
/// of dropping it silently.
pub fn leading_mention(text: &str) -> Option<(String, String)> {
    let rest = text.trim_start().strip_prefix('@')?;
    let end = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
        .unwrap_or(rest.len());
    let name = rest[..end].to_ascii_lowercase();
    let body = rest[end..].trim_start_matches([':', ',']).trim().to_owned();
    (!body.is_empty()).then_some((name, body))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appearance_round_trips_clamped_and_resets() {
        let tmp = std::env::temp_dir().join(format!("wot-appearance-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let bots = Bots::new(tmp.join("bots"));
        bots.create("ada", "# ada").unwrap();
        assert_eq!(bots.appearance("ada"), None);
        let look = BotAppearance {
            shape: Some(99),
            light: Some("#ABCDEF".into()),
            base: Some("nope".into()),
            scale: Some(7.0),
            eye_y: Some(f32::NAN),
            mood: Some("Happy".into()),
            accessory: Some("jetpack".into()),
            ..BotAppearance::default()
        };
        bots.set_appearance("ada", Some(look)).unwrap();
        let got = bots.appearance("ada").unwrap();
        assert_eq!(got.shape, Some(13));
        assert_eq!(got.light.as_deref(), Some("#abcdef"));
        assert_eq!(got.base, None, "bad colour dropped");
        assert_eq!(got.scale, Some(1.0));
        assert_eq!(got.eye_y, None);
        assert_eq!(got.mood.as_deref(), Some("happy"));
        assert_eq!(got.accessory, None, "unknown accessory dropped");
        assert!(
            !bots.dir("ada").join("ada.json").exists(),
            "kept outside the workspace"
        );
        bots.set_appearance("ada", None).unwrap();
        assert_eq!(bots.appearance("ada"), None);
        bots.set_appearance("ada", Some(BotAppearance::default()))
            .unwrap();
        assert_eq!(bots.appearance("ada"), None, "an empty face is no face");
        assert!(matches!(
            bots.set_appearance("ghost", Some(BotAppearance::default())),
            Err(BotError::Missing(_))
        ));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn display_names_are_free_form_bounded_and_clearable() {
        let tmp = std::env::temp_dir().join(format!("wot-names-{}", wot_protocol::TurnId::new()));
        let bots = Bots::new(tmp.join("bots"));
        bots.create("ada", "# ada").unwrap();
        assert_eq!(bots.display_name("ada"), None);
        bots.set_display_name("ada", Some("  Jarvis 🤖 ")).unwrap();
        assert_eq!(bots.display_name("ada").as_deref(), Some("Jarvis 🤖"));
        bots.set_appearance("ada", None).unwrap();
        assert!(bots.display_name("ada").is_some(), "face reset keeps it");
        bots.set_display_name("ada", Some(&"🤖".repeat(40)))
            .unwrap();
        for bad in ["a\nb", "a\u{7}", &"x".repeat(41)] {
            assert!(matches!(
                bots.set_display_name("ada", Some(bad)),
                Err(BotError::InvalidDisplayName)
            ));
        }
        bots.set_display_name("ada", Some("   ")).unwrap();
        assert_eq!(bots.display_name("ada"), None);
        assert!(matches!(
            bots.set_display_name("ghost", Some("x")),
            Err(BotError::Missing(_))
        ));
        let _ = std::fs::remove_dir_all(tmp);
    }

    #[test]
    fn names_are_validated() {
        for ok in ["a", "inbox", "a-b_c", "0day", &"x".repeat(32)] {
            assert!(valid_name(ok), "{ok}");
        }
        for bad in ["", "-a", "_a", "A", "a b", "a/b", "..", &"x".repeat(33)] {
            assert!(!valid_name(bad), "{bad}");
        }
    }

    #[test]
    fn mentions_only_count_at_the_start() {
        let known = |n: &str| n == "ada" || n == "bob";
        assert_eq!(
            parse_mention("@ada hello there", known),
            Some(("ada".into(), "hello there".into()))
        );
        assert_eq!(
            parse_mention("  @Bob: do it", known),
            Some(("bob".into(), "do it".into()))
        );
        assert_eq!(
            parse_mention("@ada,\nmulti\nline", known),
            Some(("ada".into(), "multi\nline".into()))
        );
        assert_eq!(parse_mention("hi @ada", known), None, "not at the start");
        assert_eq!(parse_mention("@zed hi", known), None, "unknown wot");
        assert_eq!(parse_mention("@ada", known), None, "empty body");
        assert_eq!(
            parse_mention("@adam hi", known),
            None,
            "prefix is not a match"
        );
        // The bare leading mention does not consult `known`.
        assert_eq!(
            leading_mention("@zed: hi there"),
            Some(("zed".into(), "hi there".into()))
        );
        assert_eq!(leading_mention("hi @zed"), None, "not at the start");
        assert_eq!(leading_mention("@zed"), None, "empty body");
    }

    #[test]
    fn create_update_list_roundtrip() {
        let dir = std::env::temp_dir().join(format!("wot-bots-{}", wot_protocol::TurnId::new()));
        let bots = Bots::new(&dir);
        assert!(bots.list().is_empty());
        bots.create("ada", "# ada").unwrap();
        assert!(matches!(bots.create("ada", "x"), Err(BotError::Exists(_))));
        assert!(matches!(
            bots.create("A b", "x"),
            Err(BotError::InvalidName)
        ));
        bots.update("ada", "# ada v2").unwrap();
        assert!(matches!(bots.update("bob", "x"), Err(BotError::Missing(_))));
        bots.ensure_default();
        let names: Vec<_> = bots.list().into_iter().map(|(n, _)| n).collect();
        assert_eq!(names, ["ada", "default"]);
        assert_eq!(bots.agents_md("ada"), "# ada v2");
        let big = "x".repeat(MAX_AGENTS_MD_BYTES + 1);
        assert!(matches!(bots.update("ada", &big), Err(BotError::TooLarge)));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn names_only_listing_skips_dirs_without_a_persona() {
        let dir = std::env::temp_dir().join(format!("wot-bots-{}", wot_protocol::TurnId::new()));
        let bots = Bots::new(&dir);
        bots.create("ada", "# ada").unwrap();
        // A validly named directory with no AGENTS.md, and an invalid name:
        // neither is a wot, and neither needs its (absent) persona read.
        std::fs::create_dir_all(dir.join("ghost")).unwrap();
        std::fs::create_dir_all(dir.join("Not A Wot")).unwrap();
        std::fs::write(dir.join("Not A Wot").join(AGENTS_FILE), "# x").unwrap();
        assert_eq!(bots.names(), ["ada"]);
        assert_eq!(
            bots.names(),
            bots.list().into_iter().map(|(n, _)| n).collect::<Vec<_>>(),
            "names-only agrees with the full listing's names"
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
