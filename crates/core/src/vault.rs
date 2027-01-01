//! The secret vault: API keys the user hands to a wot, stored encrypted, usable by the wot's
//! tools without the wot ever reading them.
//!
//! * Values are encrypted with ChaCha20-Poly1305 under a random master key (`vault.key`, mode
//!   0600) kept next to the ciphertext (`vault.json`). That protects backups, synced folders and
//!   accidental commits of the data directory; it does not protect against a process running as
//!   the same user. For that, the sandbox is the answer.
//! * A wot can list names, ask the user for a value and *use* a secret by name (the `bash` tool
//!   injects it as an environment variable). It never receives the value, and every tool output is
//!   scrubbed of stored values before it reaches the model, the log or a client.
//! * Secrets are private to one wot, or shared with all (`scope = "*"`).

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use serde::{Deserialize, Serialize};
use wot_protocol::SecretInfo;

pub const SHARED: &str = "*";
/// Shortest value that is scrubbed from output (shorter ones would mangle ordinary text).
const MIN_SCRUB_LEN: usize = 4;
const MAX_VALUE_BYTES: usize = 8 * 1024;
const MAX_SECRETS: usize = 200;
/// Longest internal value (an OAuth credential blob).
const MAX_INTERNAL_BYTES: usize = 64 * 1024;

/// Names the vault keeps for itself: the OAuth credentials of MCP servers. A wot can neither
/// list, store, request nor reference them (`{{secret:..}}`, `secrets: [..]`); only the daemon's
/// MCP code reads them.
pub const INTERNAL_PREFIX: &str = "MCP_OAUTH_";

pub fn is_internal(name: &str) -> bool {
    name.starts_with(INTERNAL_PREFIX)
}

#[derive(Debug, thiserror::Error)]
pub enum VaultError {
    #[error("{0}")]
    Invalid(String),
    #[error("vault storage: {0}")]
    Io(#[from] io::Error),
    #[error("the vault could not be decrypted (wrong or missing master key)")]
    Crypto,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Entry {
    nonce: String,
    ciphertext: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    autonomous: bool,
    #[serde(default)]
    hosts: Vec<String>,
    created_ms: i64,
    #[serde(default)]
    last_used_ms: Option<i64>,
}

/// `scope` (a wot name or `*`) → secret name → entry.
type Store = BTreeMap<String, BTreeMap<String, Entry>>;

pub struct Vault {
    dir: PathBuf,
    lock: Mutex<()>,
    cache: Mutex<CacheState>,
}

/// `(len, modified nanos)` of `vault.json` and `vault.key`: the cache stamp.
type Stamp = (Option<(u64, u128)>, Option<(u64, u128)>);

/// Cached scrub needles and secret lists, keyed by bot, plus batched
/// `last_used` updates not yet written back. Entries are only served while
/// the on-disk stamp matches the one they were built from, and this
/// instance's own writes invalidate them outright — so a secret added,
/// replaced or deleted through any `Vault` on this directory (mtime) or
/// this one (explicit invalidation) is never missed by `scrub`.
#[derive(Default)]
struct CacheState {
    stamp: Option<Stamp>,
    /// bot → (needle, secret name) pairs, longest needle first.
    needles: HashMap<String, Arc<Vec<(String, String)>>>,
    /// bot → visible secrets (names/descriptions/policies, no values).
    lists: HashMap<String, Arc<Vec<SecretInfo>>>,
    /// `(scope, name) → last_used_ms` pending a batched write-back.
    dirty_used: BTreeMap<(String, String), i64>,
}
/// Flush batched `last_used` updates here instead of rewriting (and fsyncing)
/// the whole vault on every `resolve`.
const DIRTY_FLUSH_AT: usize = 16;

/// What the user allows for a secret.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Policy {
    pub description: String,
    /// Used without asking each time (the guardian still reviews).
    pub autonomous: bool,
    /// Where it may be sent; patterns like `api.example.com` or `*.example.com`.
    pub hosts: Vec<String>,
}

/// Lowercased, validated host patterns.
pub fn clean_hosts(hosts: &[String]) -> Result<Vec<String>, VaultError> {
    let mut out = Vec::new();
    for h in hosts {
        let h = h.trim().to_ascii_lowercase();
        if h.is_empty() {
            continue;
        }
        let body = h.strip_prefix("*.").unwrap_or(&h);
        if body.len() > 253
            || !body.contains('.')
            || !body
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
        {
            return Err(VaultError::Invalid(format!("not a valid host: {h}")));
        }
        if !out.contains(&h) {
            out.push(h);
        }
    }
    Ok(out)
}

/// Does `host` match one of `patterns`?
pub fn host_allowed(patterns: &[String], host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    patterns.iter().any(|p| match p.strip_prefix("*.") {
        Some(base) => host.len() > base.len() + 1 && host.ends_with(&format!(".{base}")),
        None => host == *p,
    })
}

/// A secret name must be usable as an environment variable.
pub fn valid_name(name: &str) -> bool {
    let mut c = name.chars();
    c.next().is_some_and(|f| f.is_ascii_uppercase())
        && name.len() <= 64
        && c.all(|x| x.is_ascii_uppercase() || x.is_ascii_digit() || x == '_')
}

impl Vault {
    /// The vault directory (what attachments may never be copied from).
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn open(dir: impl Into<PathBuf>) -> Self {
        Self {
            dir: dir.into(),
            lock: Mutex::new(()),
            cache: Mutex::new(CacheState::default()),
        }
    }

    fn stamp_of(path: &Path) -> Option<(u64, u128)> {
        let m = std::fs::metadata(path).ok()?;
        let modified = m
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos());
        Some((m.len(), modified))
    }

    fn current_stamp(&self) -> Stamp {
        (
            Self::stamp_of(&self.data_path()),
            Self::stamp_of(&self.key_path()),
        )
    }

    /// True when the cache was built from the files as they are now; a stamp
    /// change (another instance or process rewrote the vault) drops the
    /// cached needles/lists. Batched `last_used` updates are kept either way.
    fn cache_fresh(&self, cache: &mut CacheState) -> bool {
        let stamp = self.current_stamp();
        if cache.stamp == Some(stamp) {
            return true;
        }
        cache.stamp = Some(stamp);
        cache.needles.clear();
        cache.lists.clear();
        false
    }

    /// This instance changed a secret: cached needles/lists are stale now,
    /// whatever the files' stamps say.
    fn invalidate_entry(&self, scope: &str, name: &str) {
        let mut cache = self.cache.lock().expect("vault cache poisoned");
        cache.needles.clear();
        cache.lists.clear();
        cache.stamp = None;
        cache
            .dirty_used
            .remove(&(scope.to_owned(), name.to_owned()));
    }

    fn data_path(&self) -> PathBuf {
        self.dir.join("vault.json")
    }

    fn key_path(&self) -> PathBuf {
        self.dir.join("vault.key")
    }

    fn cipher(&self, create: bool) -> Result<Option<ChaCha20Poly1305>, VaultError> {
        let path = self.key_path();
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound && create => {
                let raw: [u8; 32] = random()?;
                write_private(&self.dir, &path, B64.encode(raw).as_bytes())?;
                return Ok(Some(ChaCha20Poly1305::new(&Key::from(raw))));
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        let raw = B64
            .decode(String::from_utf8_lossy(&bytes).trim())
            .map_err(|_| VaultError::Crypto)?;
        ChaCha20Poly1305::new_from_slice(&raw)
            .map(Some)
            .map_err(|_| VaultError::Crypto)
    }

    fn load(&self) -> Result<Store, VaultError> {
        match std::fs::read(self.data_path()) {
            Ok(b) => serde_json::from_slice(&b).map_err(|e| VaultError::Invalid(e.to_string())),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Store::new()),
            Err(e) => Err(e.into()),
        }
    }

    fn save(&self, store: &Store) -> Result<(), VaultError> {
        let json =
            serde_json::to_vec_pretty(store).map_err(|e| VaultError::Invalid(e.to_string()))?;
        write_private(&self.dir, &self.data_path(), &json)?;
        Ok(())
    }

    /// Store (or replace) a secret in `scope`.
    pub fn set(
        &self,
        scope: &str,
        name: &str,
        value: &str,
        policy: &Policy,
        now_ms: i64,
    ) -> Result<(), VaultError> {
        if !valid_name(name) {
            return Err(VaultError::Invalid(
                "a secret name uses capital letters, digits and `_`, e.g. GITHUB_TOKEN".into(),
            ));
        }
        if is_internal(name) {
            return Err(VaultError::Invalid(format!(
                "names starting with {INTERNAL_PREFIX} are reserved"
            )));
        }
        let hosts = clean_hosts(&policy.hosts)?;
        if policy.autonomous && hosts.is_empty() {
            return Err(VaultError::Invalid(
                "an autonomous secret needs at least one allowed host".into(),
            ));
        }
        let value = value.trim();
        if value.len() < MIN_SCRUB_LEN || value.len() > MAX_VALUE_BYTES {
            return Err(VaultError::Invalid(format!(
                "a secret must be {MIN_SCRUB_LEN} to {MAX_VALUE_BYTES} bytes"
            )));
        }
        if value.contains('\0') {
            return Err(VaultError::Invalid("a secret cannot contain NUL".into()));
        }
        self.put(scope, name, value, policy, hosts, now_ms)
    }

    /// Store an internal value (see `INTERNAL_PREFIX`) such as an OAuth credential blob.
    pub fn set_internal(
        &self,
        scope: &str,
        name: &str,
        value: &str,
        now_ms: i64,
    ) -> Result<(), VaultError> {
        if !valid_name(name) || !is_internal(name) {
            return Err(VaultError::Invalid("not an internal name".into()));
        }
        if value.is_empty() || value.len() > MAX_INTERNAL_BYTES {
            return Err(VaultError::Invalid("internal value has a bad size".into()));
        }
        self.put(scope, name, value, &Policy::default(), Vec::new(), now_ms)
    }

    /// Read an internal value back (no "used" bookkeeping).
    pub fn get_internal(&self, scope: &str, name: &str) -> Result<Option<String>, VaultError> {
        if !is_internal(name) {
            return Err(VaultError::Invalid("not an internal name".into()));
        }
        let _g = self.lock.lock().expect("vault poisoned");
        let store = self.load()?;
        let Some(entry) = store.get(scope).and_then(|m| m.get(name)) else {
            return Ok(None);
        };
        let Some(cipher) = self.cipher(false)? else {
            return Ok(None);
        };
        self.decrypt(&cipher, entry).map(Some)
    }

    fn put(
        &self,
        scope: &str,
        name: &str,
        value: &str,
        policy: &Policy,
        hosts: Vec<String>,
        now_ms: i64,
    ) -> Result<(), VaultError> {
        let _g = self.lock.lock().expect("vault poisoned");
        let cipher = self.cipher(true)?.ok_or(VaultError::Crypto)?;
        let nonce_bytes: [u8; 12] = random()?;
        let nonce = Nonce::from(nonce_bytes);
        let ct = cipher
            .encrypt(&nonce, value.as_bytes())
            .map_err(|_| VaultError::Crypto)?;
        let mut store = self.load()?;
        if store.values().map(BTreeMap::len).sum::<usize>() >= MAX_SECRETS
            && !store.get(scope).is_some_and(|m| m.contains_key(name))
        {
            return Err(VaultError::Invalid("the vault is full".into()));
        }
        let created = store
            .get(scope)
            .and_then(|m| m.get(name))
            .map_or(now_ms, |e| e.created_ms);
        store.entry(scope.to_owned()).or_default().insert(
            name.to_owned(),
            Entry {
                nonce: B64.encode(nonce_bytes),
                ciphertext: B64.encode(ct),
                description: policy.description.chars().take(300).collect(),
                autonomous: policy.autonomous,
                hosts,
                created_ms: created,
                last_used_ms: None,
            },
        );
        self.save(&store)?;
        self.invalidate_entry(scope, name);
        Ok(())
    }

    /// Debug reset: drop every stored entry (including MCP OAuth tokens),
    /// leaving an empty `vault.json`. The master key file is deliberately
    /// kept: with no entries left it encrypts nothing, and keeping it
    /// avoids silently minting a new key on the next `set`.
    pub fn wipe_all(&self) -> Result<(), VaultError> {
        let _g = self.lock.lock().expect("vault poisoned");
        self.save(&Store::new())
    }

    pub fn delete(&self, scope: &str, name: &str) -> Result<bool, VaultError> {
        let _g = self.lock.lock().expect("vault poisoned");
        let mut store = self.load()?;
        let removed = store
            .get_mut(scope)
            .is_some_and(|m| m.remove(name).is_some());
        if removed {
            store.retain(|_, m| !m.is_empty());
            self.save(&store)?;
            self.invalidate_entry(scope, name);
        }
        Ok(removed)
    }

    fn decrypt(&self, cipher: &ChaCha20Poly1305, e: &Entry) -> Result<String, VaultError> {
        let nonce = B64.decode(&e.nonce).map_err(|_| VaultError::Crypto)?;
        let ct = B64.decode(&e.ciphertext).map_err(|_| VaultError::Crypto)?;
        let nonce = Nonce::try_from(nonce.as_slice()).map_err(|_| VaultError::Crypto)?;
        let plain = cipher
            .decrypt(&nonce, ct.as_slice())
            .map_err(|_| VaultError::Crypto)?;
        String::from_utf8(plain).map_err(|_| VaultError::Crypto)
    }

    /// Names and descriptions visible to `bot` (its own, then the shared ones). No values.
    pub fn list(&self, bot: &str) -> Result<Vec<SecretInfo>, VaultError> {
        let mut out = (*self.list_arc(bot)?).clone();
        // The cache may predate a batched `resolve`: overlay its timestamps
        // on every call so uses read back before the file catches up.
        let cache = self.cache.lock().expect("vault cache poisoned");
        if !cache.dirty_used.is_empty() {
            for info in &mut out {
                let scope = if info.shared { SHARED } else { bot };
                if let Some(ts) = cache.dirty_used.get(&(scope.to_owned(), info.name.clone())) {
                    info.last_used_ms = Some(*ts);
                }
            }
        }
        Ok(out)
    }

    /// The cached list for `bot` (see `CacheState`): rebuilt from the file
    /// only when the stamp changed or this instance wrote a secret.
    fn list_arc(&self, bot: &str) -> Result<Arc<Vec<SecretInfo>>, VaultError> {
        {
            let mut cache = self.cache.lock().expect("vault cache poisoned");
            if self.cache_fresh(&mut cache)
                && let Some(list) = cache.lists.get(bot)
            {
                return Ok(list.clone());
            }
        }
        let _g = self.lock.lock().expect("vault poisoned");
        {
            let mut cache = self.cache.lock().expect("vault cache poisoned");
            if self.cache_fresh(&mut cache)
                && let Some(list) = cache.lists.get(bot)
            {
                return Ok(list.clone());
            }
        }
        let store = self.load()?;
        let mut out = Vec::new();
        for (scope, shared) in [(bot, false), (SHARED, true)] {
            for (name, e) in store.get(scope).into_iter().flatten() {
                if is_internal(name) {
                    continue;
                }
                if !shared || !out.iter().any(|o: &SecretInfo| &o.name == name) {
                    out.push(SecretInfo {
                        name: name.clone(),
                        description: e.description.clone(),
                        autonomous: e.autonomous,
                        hosts: e.hosts.clone(),
                        shared,
                        created_ms: e.created_ms,
                        last_used_ms: e.last_used_ms,
                    });
                }
            }
        }
        // Overlay batched (not yet written back) uses, so `last_used_ms`
        // reads back at once even though the file catches up later.
        {
            let cache = self.cache.lock().expect("vault cache poisoned");
            for info in &mut out {
                let scope = if info.shared { SHARED } else { bot };
                if let Some(ts) = cache.dirty_used.get(&(scope.to_owned(), info.name.clone())) {
                    info.last_used_ms = Some(*ts);
                }
            }
        }
        let arc = Arc::new(out);
        {
            let mut cache = self.cache.lock().expect("vault cache poisoned");
            cache.stamp = Some(self.current_stamp());
            cache.lists.insert(bot.to_owned(), arc.clone());
        }
        Ok(arc)
    }

    /// The policy of the secret `bot` would get under `name` (its own first, then shared).
    pub fn policy(&self, bot: &str, name: &str) -> Option<Policy> {
        self.list_arc(bot)
            .ok()?
            .iter()
            .find(|s| s.name == name)
            .map(|s| Policy {
                description: s.description.clone(),
                autonomous: s.autonomous,
                hosts: s.hosts.clone(),
            })
    }

    pub fn exists(&self, bot: &str, name: &str) -> bool {
        self.list_arc(bot)
            .is_ok_and(|l| l.iter().any(|s| s.name == name))
    }

    /// Write batched `last_used` updates back (see `resolve`). Called when
    /// enough uses pile up, explicitly, and on drop.
    pub fn flush(&self) -> Result<(), VaultError> {
        let _g = self.lock.lock().expect("vault poisoned");
        self.flush_locked()
    }

    fn flush_locked(&self) -> Result<(), VaultError> {
        let dirty: BTreeMap<(String, String), i64> = {
            let mut cache = self.cache.lock().expect("vault cache poisoned");
            std::mem::take(&mut cache.dirty_used)
        };
        if dirty.is_empty() {
            return Ok(());
        }
        let result = (|| {
            let mut store = self.load()?;
            for ((scope, name), ts) in &dirty {
                if let Some(entry) = store.get_mut(scope).and_then(|m| m.get_mut(name)) {
                    entry.last_used_ms = Some(*ts);
                }
            }
            self.save(&store)
        })();
        if result.is_err() {
            // Put the updates back; losing them silently is worse than a
            // stale timestamp, and the next flush retries the write.
            let mut cache = self.cache.lock().expect("vault cache poisoned");
            cache.dirty_used.extend(dirty);
        }
        result
    }

    /// The values of `names` for `bot` (its own win over shared), recording the use. Only the
    /// tool layer calls this, to put them in a child process's environment.
    ///
    /// Uses are batched in memory (`CacheState::dirty_used`) and written back
    /// by `flush` instead of rewriting and fsyncing the vault on every call;
    /// `list` already reports the batched timestamps.
    pub fn resolve(
        &self,
        bot: &str,
        names: &[String],
        now_ms: i64,
    ) -> Result<Vec<(String, String)>, VaultError> {
        let _g = self.lock.lock().expect("vault poisoned");
        let store = self.load()?;
        let Some(cipher) = self.cipher(false)? else {
            return Err(VaultError::Invalid("the vault is empty".into()));
        };
        let mut out = Vec::new();
        let mut used: Vec<(String, String)> = Vec::new();
        for name in names {
            if is_internal(name) {
                return Err(VaultError::Invalid(format!("no secret named {name}")));
            }
            let scope = [bot, SHARED]
                .into_iter()
                .find(|s| store.get(*s).is_some_and(|m| m.contains_key(name)));
            let Some(scope) = scope else {
                return Err(VaultError::Invalid(format!("no secret named {name}")));
            };
            let entry = store
                .get(scope)
                .and_then(|m| m.get(name))
                .expect("found above");
            out.push((name.clone(), self.decrypt(&cipher, entry)?));
            used.push((scope.to_owned(), name.clone()));
        }
        {
            let mut cache = self.cache.lock().expect("vault cache poisoned");
            for key in used {
                cache.dirty_used.insert(key, now_ms);
            }
        }
        if self
            .cache
            .lock()
            .expect("vault cache poisoned")
            .dirty_used
            .len()
            >= DIRTY_FLUSH_AT
        {
            self.flush_locked()?;
        }
        Ok(out)
    }

    /// `text` with every secret `bot` can use replaced by `[secret:NAME]`. Applied to all tool
    /// output. Catches the value and its base64 / URL-encoded forms, nothing cleverer.
    pub fn scrub(&self, bot: &str, text: &str) -> String {
        self.scrub_text(bot, text).into_owned()
    }

    /// Borrowing `scrub`: the input itself when no needle occurs in it (the
    /// common case), a scrubbed copy only on a hit. Needles are cached per
    /// bot (see `CacheState`), so this decrypts nothing per call.
    pub fn scrub_text<'a>(&self, bot: &str, text: &'a str) -> Cow<'a, str> {
        let needles = self.needles_for(bot);
        if needles.is_empty() || needles.iter().all(|(n, _)| !text.contains(n.as_str())) {
            return Cow::Borrowed(text);
        }
        let mut out = text.to_owned();
        for (v, name) in needles.iter() {
            if out.contains(v.as_str()) {
                out = out.replace(v.as_str(), &format!("[secret:{name}]"));
            }
        }
        Cow::Owned(out)
    }

    /// The cached needle set for `bot`: every value it can use (its own and
    /// the shared ones, internal credentials included) in raw, base64,
    /// URL-encoded and backslash/quote-escaped form, longest first. Built
    /// from the encrypted store on a cache miss, exactly as `scrub` built
    /// it inline before.
    fn needles_for(&self, bot: &str) -> Arc<Vec<(String, String)>> {
        {
            let mut cache = self.cache.lock().expect("vault cache poisoned");
            if self.cache_fresh(&mut cache)
                && let Some(needles) = cache.needles.get(bot)
            {
                return needles.clone();
            }
        }
        let _g = self.lock.lock().expect("vault poisoned");
        {
            let mut cache = self.cache.lock().expect("vault cache poisoned");
            if self.cache_fresh(&mut cache)
                && let Some(needles) = cache.needles.get(bot)
            {
                return needles.clone();
            }
        }
        let mut needles: Vec<(String, String)> = Vec::new();
        if let (Ok(store), Ok(Some(cipher))) = (self.load(), self.cipher(false)) {
            for scope in [bot, SHARED] {
                for (name, e) in store.get(scope).into_iter().flatten() {
                    let Ok(v) = self.decrypt(&cipher, e) else {
                        continue;
                    };
                    for form in [
                        v.clone(),
                        B64.encode(v.as_bytes()),
                        url_encode(&v),
                        v.replace('\\', "\\\\").replace('"', "\\\""),
                    ] {
                        if form.len() >= MIN_SCRUB_LEN {
                            needles.push((form, name.clone()));
                        }
                    }
                }
            }
            needles.sort_by_key(|(v, _)| std::cmp::Reverse(v.len()));
        }
        let arc = Arc::new(needles);
        {
            let mut cache = self.cache.lock().expect("vault cache poisoned");
            cache.stamp = Some(self.current_stamp());
            cache.needles.insert(bot.to_owned(), arc.clone());
        }
        arc
    }
}

impl Drop for Vault {
    /// Last chance to write batched `last_used` updates back. Best-effort:
    /// a failed flush only loses usage timestamps, never secrets.
    fn drop(&mut self) {
        let _ = self.flush();
    }
}

/// A fresh random token (32 hex characters), e.g. for the Windows IPC endpoint file.
pub fn random_token() -> io::Result<String> {
    use std::fmt::Write;
    Ok(random::<16>()?.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    }))
}

/// Random bytes from the operating system.
fn random<const N: usize>() -> io::Result<[u8; N]> {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).map_err(|e| io::Error::other(e.to_string()))?;
    Ok(b)
}

fn url_encode(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

/// Replace `path` atomically with a file only this user can read, in a directory only they can open.
#[cfg(unix)]
pub fn write_private(dir: &Path, path: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    let tmp = path.with_extension("tmp");
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    std::fs::rename(tmp, path)
}

#[cfg(not(unix))]
pub fn write_private(dir: &Path, path: &Path, bytes: &[u8]) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(path, bytes)
}

/// What a tool needs to use secrets: the vault and whose secrets they are.
#[derive(Clone)]
pub struct VaultCtx {
    pub vault: std::sync::Arc<Vault>,
    pub bot: String,
}

impl std::fmt::Debug for VaultCtx {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "VaultCtx({})", self.bot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::testutil::TempDir;

    fn desc(d: &str) -> Policy {
        Policy {
            description: d.into(),
            ..Policy::default()
        }
    }

    #[test]
    fn stores_encrypted_lists_names_only_and_resolves_for_the_owner() {
        let d = TempDir::new();
        let v = Vault::open(d.path());
        v.set(
            "ada",
            "GITHUB_TOKEN",
            "ghp_supersecretvalue",
            &desc("for the gh api"),
            5,
        )
        .unwrap();
        let on_disk = std::fs::read_to_string(d.path().join("vault.json")).unwrap();
        assert!(!on_disk.contains("ghp_supersecretvalue"));
        let l = v.list("ada").unwrap();
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].name, "GITHUB_TOKEN");
        assert!(v.list("bob").unwrap().is_empty());
        let got = v.resolve("ada", &["GITHUB_TOKEN".into()], 9).unwrap();
        assert_eq!(got[0].1, "ghp_supersecretvalue");
        assert_eq!(v.list("ada").unwrap()[0].last_used_ms, Some(9));
        assert!(v.resolve("bob", &["GITHUB_TOKEN".into()], 9).is_err());
        // A new Vault on the same directory reads it back (the key is persisted).
        let again = Vault::open(d.path());
        assert_eq!(
            again.resolve("ada", &["GITHUB_TOKEN".into()], 1).unwrap()[0].1,
            "ghp_supersecretvalue"
        );
    }

    #[test]
    fn shared_secrets_reach_every_wot_and_private_ones_win() {
        let d = TempDir::new();
        let v = Vault::open(d.path());
        v.set(SHARED, "API_KEY", "shared-value-1", &Policy::default(), 1)
            .unwrap();
        assert_eq!(
            v.resolve("bob", &["API_KEY".into()], 1).unwrap()[0].1,
            "shared-value-1"
        );
        v.set("bob", "API_KEY", "bobs-own-value", &Policy::default(), 1)
            .unwrap();
        assert_eq!(
            v.resolve("bob", &["API_KEY".into()], 1).unwrap()[0].1,
            "bobs-own-value"
        );
        assert_eq!(v.list("bob").unwrap().len(), 1);
        assert!(v.delete("bob", "API_KEY").unwrap());
        assert_eq!(
            v.resolve("bob", &["API_KEY".into()], 1).unwrap()[0].1,
            "shared-value-1"
        );
    }

    #[test]
    fn scrub_removes_values_and_common_encodings() {
        let d = TempDir::new();
        let v = Vault::open(d.path());
        v.set("ada", "TOKEN", "abc/def+123==", &Policy::default(), 1)
            .unwrap();
        let b64 = B64.encode("abc/def+123==");
        let text = format!("raw abc/def+123== b64 {b64} url abc%2Fdef%2B123%3D%3D ok");
        let out = v.scrub("ada", &text);
        assert!(!out.contains("abc/def"));
        assert!(!out.contains(&b64));
        assert!(!out.contains("abc%2Fdef"));
        assert_eq!(out.matches("[secret:TOKEN]").count(), 3);
        // Another wot's output is untouched.
        assert_eq!(v.scrub("bob", &text), text);
    }

    #[test]
    fn validates_names_and_values() {
        let d = TempDir::new();
        let v = Vault::open(d.path());
        assert!(
            v.set("ada", "lower", "valuevalue", &Policy::default(), 1)
                .is_err()
        );
        assert!(
            v.set("ada", "1BAD", "valuevalue", &Policy::default(), 1)
                .is_err()
        );
        assert!(
            v.set("ada", "OK_NAME", "ab", &Policy::default(), 1)
                .is_err()
        );
        assert!(
            v.set("ada", "OK_NAME", "valuevalue", &Policy::default(), 1)
                .is_ok()
        );
        assert!(valid_name("A") && !valid_name("A-B"));
    }

    #[test]
    fn autonomy_needs_hosts_and_hosts_match_exactly_or_by_subdomain() {
        let d = TempDir::new();
        let v = Vault::open(d.path());
        let auto = |hosts: &[&str]| Policy {
            description: String::new(),
            autonomous: true,
            hosts: hosts.iter().map(|h| (*h).to_owned()).collect(),
        };
        assert!(v.set("ada", "LI", "valuevalue", &auto(&[]), 1).is_err());
        assert!(
            v.set("ada", "LI", "valuevalue", &auto(&["localhost"]), 1)
                .is_err()
        );
        v.set(
            "ada",
            "LI",
            "valuevalue",
            &auto(&["API.LinkedIn.com", "*.licdn.com"]),
            1,
        )
        .unwrap();
        let p = v.policy("ada", "LI").unwrap();
        assert!(p.autonomous);
        assert!(host_allowed(&p.hosts, "api.linkedin.com"));
        assert!(host_allowed(&p.hosts, "media.licdn.com"));
        assert!(!host_allowed(&p.hosts, "licdn.com"));
        assert!(!host_allowed(&p.hosts, "evil-api.linkedin.com"));
        assert!(!host_allowed(&p.hosts, "api.linkedin.com.evil.io"));
    }

    #[cfg(unix)]
    #[test]
    fn files_are_private() {
        use std::os::unix::fs::PermissionsExt;
        let d = TempDir::new();
        let v = Vault::open(d.path().join("vault"));
        v.set("ada", "TOKEN", "valuevalue", &Policy::default(), 1)
            .unwrap();
        for f in ["vault.json", "vault.key"] {
            let m = std::fs::metadata(d.path().join("vault").join(f)).unwrap();
            assert_eq!(m.permissions().mode() & 0o777, 0o600);
        }
    }

    #[test]
    fn scrub_cache_covers_escaped_form_and_invalidates_on_change() {
        let d = TempDir::new();
        let v = Vault::open(d.path());
        // Empty vault: no needles, input borrowed back untouched.
        assert!(matches!(
            v.scrub_text("ada", "plain"),
            Cow::Borrowed("plain")
        ));
        v.set("ada", "TOKEN", "first-value-1", &Policy::default(), 1)
            .unwrap();
        v.set("ada", "ESCY", "a\"b\\cdef", &Policy::default(), 1)
            .unwrap();
        // The cached needles include the JSON-escaped form.
        let escaped = "a\\\"b\\\\cdef";
        let out = v.scrub("ada", &format!("raw a\"b\\cdef esc {escaped} ok"));
        assert_eq!(out.matches("[secret:ESCY]").count(), 2, "{out}");
        assert_eq!(v.scrub("ada", "leak first-value-1"), "leak [secret:TOKEN]");
        assert!(matches!(
            v.scrub_text("ada", "nothing here"),
            Cow::Borrowed(_)
        ));

        // Replacing a value invalidates the cache: old form passes through
        // (borrowed), new form is scrubbed.
        v.set("ada", "TOKEN", "second-value-2", &Policy::default(), 2)
            .unwrap();
        assert!(matches!(
            v.scrub_text("ada", "first-value-1"),
            Cow::Borrowed("first-value-1")
        ));
        assert_eq!(v.scrub("ada", "leak second-value-2"), "leak [secret:TOKEN]");

        // Deleting does too.
        assert!(v.delete("ada", "TOKEN").unwrap());
        assert!(matches!(
            v.scrub_text("ada", "second-value-2"),
            Cow::Borrowed("second-value-2")
        ));
    }

    #[test]
    fn resolve_batches_last_used_until_flush() {
        let d = TempDir::new();
        let v = Vault::open(d.path());
        v.set("ada", "TOKEN", "valuevalue", &Policy::default(), 1)
            .unwrap();
        v.resolve("ada", &["TOKEN".into()], 42).unwrap();
        // This instance reports the use at once (overlay)…
        assert_eq!(v.list("ada").unwrap()[0].last_used_ms, Some(42));
        // …but the file does not have it yet (a fresh instance proves it).
        let again = Vault::open(d.path());
        assert_eq!(again.list("ada").unwrap()[0].last_used_ms, None);
        drop(again);
        v.flush().unwrap();
        let after = Vault::open(d.path());
        assert_eq!(after.list("ada").unwrap()[0].last_used_ms, Some(42));
    }

    #[test]
    fn internal_values_are_invisible_and_unusable_to_wots() {
        let d = TempDir::new();
        let v = Vault::open(d.path());
        v.set_internal(
            "ada",
            "MCP_OAUTH_GITHUB",
            "{\"access_token\":\"abc123456\"}",
            1,
        )
        .unwrap();
        assert_eq!(
            v.get_internal("ada", "MCP_OAUTH_GITHUB")
                .unwrap()
                .as_deref(),
            Some("{\"access_token\":\"abc123456\"}")
        );
        assert_eq!(v.get_internal("bob", "MCP_OAUTH_GITHUB").unwrap(), None);
        assert!(v.list("ada").unwrap().is_empty(), "not listed");
        assert!(v.policy("ada", "MCP_OAUTH_GITHUB").is_none());
        assert!(!v.exists("ada", "MCP_OAUTH_GITHUB"));
        // a wot cannot reference it, nor store one under a reserved name
        assert!(v.resolve("ada", &["MCP_OAUTH_GITHUB".into()], 1).is_err());
        assert!(
            v.set(
                "ada",
                "MCP_OAUTH_X",
                "some-value-1234",
                &Policy::default(),
                1
            )
            .is_err()
        );
        // and ordinary names cannot be read through the internal door
        v.set("ada", "TOKEN", "plain-secret-1", &Policy::default(), 1)
            .unwrap();
        assert!(v.get_internal("ada", "TOKEN").is_err());
        // the blob is encrypted at rest
        let on_disk = std::fs::read_to_string(d.path().join("vault.json")).unwrap();
        assert!(!on_disk.contains("abc123456"));
        assert!(v.delete("ada", "MCP_OAUTH_GITHUB").unwrap());
    }
}
