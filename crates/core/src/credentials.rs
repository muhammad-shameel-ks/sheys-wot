//! Local credential storage (`credentials.json`, mode 0600 in a 0700 directory).
//!
//! This is the interim store. The encrypted secret vault from the blueprint will
//! replace it; callers only use [`CredentialStore`] and [`resolve`].

use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Provider id for the OpenCode Go subscription.
pub const OPENCODE_GO: &str = "opencode-go";
/// Environment variable that overrides any stored OpenCode Go key.
pub const OPENCODE_KEY_ENV: &str = "OPENCODE_API_KEY";

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn dir_from(override_var: &str, xdg_var: &str, home_rel: &str) -> PathBuf {
    if let Some(p) = std::env::var_os(override_var).filter(|v| !v.is_empty()) {
        return PathBuf::from(p);
    }
    if let Some(p) = std::env::var_os(xdg_var).filter(|v| !v.is_empty()) {
        return PathBuf::from(p).join("sheys-wot");
    }
    home().join(home_rel).join("sheys-wot")
}

/// `$WOT_CONFIG_DIR`, else `$XDG_CONFIG_HOME/sheys-wot`, else `~/.config/sheys-wot`.
pub fn config_dir() -> PathBuf {
    dir_from("WOT_CONFIG_DIR", "XDG_CONFIG_HOME", ".config")
}

/// `$WOT_DATA_DIR`, else `$XDG_DATA_HOME/sheys-wot`, else `~/.local/share/sheys-wot`.
pub fn data_dir() -> PathBuf {
    dir_from("WOT_DATA_DIR", "XDG_DATA_HOME", ".local/share")
}

#[derive(Serialize, Deserialize, Default)]
struct File {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    providers: BTreeMap<String, Entry>,
}

#[derive(Serialize, Deserialize)]
struct Entry {
    api_key: String,
}

pub struct CredentialStore {
    path: PathBuf,
}

impl CredentialStore {
    pub fn default_location() -> Self {
        Self::at(config_dir())
    }

    pub fn at(dir: impl AsRef<Path>) -> Self {
        Self {
            path: dir.as_ref().join("credentials.json"),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn load(&self) -> io::Result<File> {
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
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(File::default()),
            Err(e) => Err(e),
        }
    }

    fn save(&self, file: &File) -> io::Result<()> {
        let dir = self.path.parent().unwrap_or(Path::new("."));
        create_private_dir(dir)?;
        let tmp = self.path.with_extension("json.tmp");
        write_private(&tmp, serde_json::to_string_pretty(file)?.as_bytes())?;
        std::fs::rename(&tmp, &self.path)
    }

    pub fn get(&self, provider: &str) -> io::Result<Option<String>> {
        Ok(self.load()?.providers.remove(provider).map(|e| e.api_key))
    }

    pub fn set(&self, provider: &str, api_key: &str) -> io::Result<()> {
        let mut file = self.load()?;
        file.version = 1;
        file.providers.insert(
            provider.to_owned(),
            Entry {
                api_key: api_key.to_owned(),
            },
        );
        self.save(&file)
    }

    /// Returns whether a key was actually removed.
    pub fn remove(&self, provider: &str) -> io::Result<bool> {
        let mut file = self.load()?;
        let existed = file.providers.remove(provider).is_some();
        if existed {
            self.save(&file)?;
        }
        Ok(existed)
    }
}

#[cfg(unix)]
fn create_private_dir(dir: &Path) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
}

#[cfg(not(unix))]
fn create_private_dir(dir: &Path) -> io::Result<()> {
    std::fs::create_dir_all(dir)
}

#[cfg(unix)]
fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)?;
    f.write_all(bytes)?;
    f.sync_all()
}

#[cfg(not(unix))]
fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    std::fs::write(path, bytes)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeySource {
    Env(&'static str),
    Stored,
}

pub struct ResolvedKey {
    pub key: String,
    pub source: KeySource,
}

impl std::fmt::Debug for ResolvedKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ResolvedKey")
            .field("key", &mask(&self.key))
            .field("source", &self.source)
            .finish()
    }
}

/// Environment variable first, then the stored credential.
pub fn resolve(
    store: &CredentialStore,
    provider: &str,
    env_var: &'static str,
) -> io::Result<Option<ResolvedKey>> {
    resolve_with(store, provider, env_var, |n| std::env::var(n).ok())
}

pub fn resolve_with(
    store: &CredentialStore,
    provider: &str,
    env_var: &'static str,
    env: impl Fn(&str) -> Option<String>,
) -> io::Result<Option<ResolvedKey>> {
    if let Some(key) = env(env_var)
        .map(|k| k.trim().to_owned())
        .filter(|k| !k.is_empty())
    {
        return Ok(Some(ResolvedKey {
            key,
            source: KeySource::Env(env_var),
        }));
    }
    Ok(store.get(provider)?.map(|key| ResolvedKey {
        key,
        source: KeySource::Stored,
    }))
}

/// `••••1a2b`: never show more than the last four characters.
pub fn mask(key: &str) -> String {
    let tail: String = key
        .chars()
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    if key.chars().count() <= 8 {
        "••••".to_owned()
    } else {
        format!("••••{tail}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::testutil::TempDir;

    #[test]
    fn set_get_remove_roundtrip() {
        let d = TempDir::new();
        let s = CredentialStore::at(d.path().join("cfg"));
        assert_eq!(s.get(OPENCODE_GO).unwrap(), None);
        s.set(OPENCODE_GO, "sk-test-1234567890").unwrap();
        s.set("other", "x").unwrap();
        assert_eq!(
            s.get(OPENCODE_GO).unwrap().as_deref(),
            Some("sk-test-1234567890")
        );
        assert!(s.remove(OPENCODE_GO).unwrap());
        assert!(!s.remove(OPENCODE_GO).unwrap());
        assert_eq!(
            s.get("other").unwrap().as_deref(),
            Some("x"),
            "other providers survive"
        );
    }

    #[cfg(unix)]
    #[test]
    fn file_and_dir_are_private() {
        use std::os::unix::fs::PermissionsExt;
        let d = TempDir::new();
        let s = CredentialStore::at(d.path().join("cfg"));
        s.set(OPENCODE_GO, "k").unwrap();
        let file_mode = std::fs::metadata(s.path()).unwrap().permissions().mode() & 0o777;
        let dir_mode = std::fs::metadata(s.path().parent().unwrap())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(file_mode, 0o600);
        assert_eq!(dir_mode, 0o700);
        // No temp file is left behind.
        assert!(!s.path().with_extension("json.tmp").exists());
    }

    #[test]
    fn env_beats_stored_and_blank_env_is_ignored() {
        let d = TempDir::new();
        let s = CredentialStore::at(d.path());
        s.set(OPENCODE_GO, "stored-key-123456").unwrap();

        let r = resolve_with(&s, OPENCODE_GO, OPENCODE_KEY_ENV, |_| {
            Some("  env-key-123456 ".into())
        })
        .unwrap()
        .unwrap();
        assert_eq!(
            (r.key.as_str(), r.source),
            ("env-key-123456", KeySource::Env(OPENCODE_KEY_ENV))
        );

        let r = resolve_with(&s, OPENCODE_GO, OPENCODE_KEY_ENV, |_| Some("   ".into()))
            .unwrap()
            .unwrap();
        assert_eq!(
            (r.key.as_str(), r.source),
            ("stored-key-123456", KeySource::Stored)
        );

        let empty = CredentialStore::at(d.path().join("none"));
        assert!(
            resolve_with(&empty, OPENCODE_GO, OPENCODE_KEY_ENV, |_| None)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn corrupt_file_is_an_error_not_a_silent_reset() {
        let d = TempDir::new();
        let s = CredentialStore::at(d.path());
        std::fs::write(s.path(), "{not json").unwrap();
        assert!(s.get(OPENCODE_GO).is_err());
        assert!(
            s.set(OPENCODE_GO, "k").is_err(),
            "must not overwrite a file we couldn't parse"
        );
    }

    #[test]
    fn masking_never_reveals_more_than_four_chars() {
        assert_eq!(mask("abcdefghijklmnop"), "••••mnop");
        assert_eq!(mask("short"), "••••");
        let r = ResolvedKey {
            key: "secret-key-abcdef".into(),
            source: KeySource::Stored,
        };
        assert!(!format!("{r:?}").contains("secret"));
    }
}
