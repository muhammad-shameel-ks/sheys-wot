//! User settings (`settings.json` next to the credentials). Not secret, so default permissions.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use wot_protocol::ApprovalMode;

use crate::llm::Effort;

/// Used when neither `-m` nor a saved default is given.
pub const FALLBACK_MODEL: &str = "kimi-k3";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_model: Option<String>,
    /// `None` = auto: the model's own default is used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_effort: Option<Effort>,
    /// `None` = `ask`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_mode: Option<ApprovalMode>,
    /// Background learning (post-task skill review, idle dreaming, skill housekeeping).
    /// `None` = on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passive_learning: Option<bool>,
}

impl Settings {
    pub fn passive_enabled(&self) -> bool {
        self.passive_learning.unwrap_or(true)
    }

    /// The model to use when the user did not pass one.
    pub fn model_or_fallback(&self) -> String {
        self.default_model
            .clone()
            .unwrap_or_else(|| FALLBACK_MODEL.to_owned())
    }
}

pub struct SettingsStore {
    path: PathBuf,
}

impl SettingsStore {
    pub fn default_location() -> Self {
        Self::at(crate::credentials::config_dir())
    }

    pub fn at(dir: impl AsRef<Path>) -> Self {
        Self {
            path: dir.as_ref().join("settings.json"),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn load(&self) -> io::Result<Settings> {
        match std::fs::read_to_string(&self.path) {
            Ok(text) => serde_json::from_str(&text).map_err(|e| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "{} is not valid JSON ({e}); fix or delete it",
                        self.path.display()
                    ),
                )
            }),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Settings::default()),
            Err(e) => Err(e),
        }
    }

    pub fn save(&self, settings: &Settings) -> io::Result<()> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(settings)?)?;
        std::fs::rename(&tmp, &self.path)
    }

    /// `None` clears the setting (auto).
    pub fn set_default_effort(&self, effort: Option<Effort>) -> io::Result<()> {
        let mut s = self.load()?;
        s.default_effort = effort;
        self.save(&s)
    }

    pub fn set_default_mode(&self, mode: ApprovalMode) -> io::Result<()> {
        let mut s = self.load()?;
        s.default_mode = Some(mode);
        self.save(&s)
    }

    pub fn set_passive_learning(&self, on: bool) -> io::Result<()> {
        let mut s = self.load()?;
        s.passive_learning = Some(on);
        self.save(&s)
    }

    pub fn set_default_model(&self, model: &str) -> io::Result<()> {
        let mut s = self.load()?;
        s.default_model = Some(model.to_owned());
        self.save(&s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::testutil::TempDir;

    #[test]
    fn missing_file_means_defaults_and_roundtrips() {
        let d = TempDir::new();
        let s = SettingsStore::at(d.path().join("cfg"));
        assert_eq!(s.load().unwrap(), Settings::default());
        assert_eq!(s.load().unwrap().model_or_fallback(), FALLBACK_MODEL);

        s.set_default_model("glm-5.4").unwrap();
        assert_eq!(s.load().unwrap().default_model.as_deref(), Some("glm-5.4"));
        assert_eq!(s.load().unwrap().model_or_fallback(), "glm-5.4");
        assert!(!s.path().with_extension("json.tmp").exists());
    }

    #[test]
    fn effort_roundtrips_and_can_be_cleared() {
        let d = TempDir::new();
        let s = SettingsStore::at(d.path());
        s.set_default_model("m").unwrap();
        s.set_default_effort(Some(Effort::High)).unwrap();
        let loaded = s.load().unwrap();
        assert_eq!(
            (loaded.default_model.as_deref(), loaded.default_effort),
            (Some("m"), Some(Effort::High))
        );
        assert!(
            std::fs::read_to_string(s.path())
                .unwrap()
                .contains("\"high\"")
        );
        s.set_default_effort(None).unwrap();
        assert_eq!(s.load().unwrap().default_effort, None);
        assert!(
            !std::fs::read_to_string(s.path())
                .unwrap()
                .contains("effort")
        );
        assert_eq!(s.load().unwrap().default_model.as_deref(), Some("m"));
    }

    #[test]
    fn corrupt_file_errors_instead_of_resetting() {
        let d = TempDir::new();
        let s = SettingsStore::at(d.path());
        std::fs::write(s.path(), "{nope").unwrap();
        assert!(s.load().is_err());
        assert!(s.set_default_model("x").is_err());
    }

    #[test]
    fn unknown_fields_are_tolerated() {
        let d = TempDir::new();
        let s = SettingsStore::at(d.path());
        std::fs::write(s.path(), r#"{"default_model":"a","future_flag":true}"#).unwrap();
        assert_eq!(s.load().unwrap().default_model.as_deref(), Some("a"));
    }
}
