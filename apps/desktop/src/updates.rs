//! In-app updater mechanics: release check (GitHub releases API), changelog
//! extraction, checksum verification, archive unpacking, binary replacement
//! (desktop app + `wot` + `wotd`) and daemon restart.
//!
//! The desktop links no HTTP client and no async runtime on purpose, so the
//! network/archive steps shell out to the same tools `install.sh` /
//! `install.ps1` rely on (`curl`/`wget`, `tar` or PowerShell `Expand-Archive`).
//! Checksum verification and version comparison stay in Rust (pure, tested).
//!
//! Events are pushed to the UI inbox as `{"type":"_update", ...}` messages,
//! folded by `updates_page::handle_update`.

use std::collections::VecDeque;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rune::Waker;
use serde_json::{Value, json};

use crate::ipc;

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
const DEFAULT_REPO: &str = "muhammad-shameel-ks/sheys-wot";
const CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);

type Inbox = Arc<Mutex<VecDeque<Value>>>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub tag: String,
    pub published_at: String,
    /// Release changelog (markdown), without the installer footer.
    pub notes: String,
}

// ---------------------------------------------------------------- semver

#[derive(Clone, Debug, PartialEq, Eq)]
struct Semver {
    core: [u64; 3],
    pre: Vec<String>,
}

fn parse_semver(raw: &str) -> Option<Semver> {
    let s = raw.trim().strip_prefix(['v', 'V']).unwrap_or(raw.trim());
    let s = s.split('+').next().unwrap_or(s);
    let (core, pre) = match s.split_once('-') {
        Some((c, p)) => (c, Some(p)),
        None => (s, None),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    let pre = match pre {
        Some(p) if !p.is_empty() => p.split('.').map(str::to_string).collect(),
        Some(_) => return None,
        None => Vec::new(),
    };
    Some(Semver {
        core: [major, minor, patch],
        pre,
    })
}

fn cmp_semver(a: &Semver, b: &Semver) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    a.core
        .cmp(&b.core)
        .then_with(|| match (a.pre.is_empty(), b.pre.is_empty()) {
            (true, true) => Ordering::Equal,
            (true, false) => Ordering::Greater,
            (false, true) => Ordering::Less,
            (false, false) => {
                for (x, y) in a.pre.iter().zip(b.pre.iter()) {
                    let ord = match (x.parse::<u64>(), y.parse::<u64>()) {
                        (Ok(xn), Ok(yn)) => xn.cmp(&yn),
                        (Ok(_), Err(_)) => Ordering::Less,
                        (Err(_), Ok(_)) => Ordering::Greater,
                        (Err(_), Err(_)) => x.cmp(y),
                    };
                    if ord != Ordering::Equal {
                        return ord;
                    }
                }
                a.pre.len().cmp(&b.pre.len())
            }
        })
}

/// SemVer precedence: is `a` strictly newer than `b`? Unparseable versions
/// never compare newer.
pub fn version_gt(a: &str, b: &str) -> bool {
    match (parse_semver(a), parse_semver(b)) {
        (Some(x), Some(y)) => cmp_semver(&x, &y) == std::cmp::Ordering::Greater,
        _ => false,
    }
}

// ---------------------------------------------------------------- release / changelog

fn release_from_value(r: &Value) -> Result<Release, String> {
    let tag = r
        .get("tag_name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "the latest release has no tag".to_string())?
        .to_string();
    if !tag
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_'))
    {
        return Err(format!("release tag '{tag}' has unsupported characters"));
    }
    let version = tag.strip_prefix('v').unwrap_or(&tag).to_string();
    if parse_semver(&version).is_none() {
        return Err(format!("release tag '{tag}' is not a version"));
    }
    let body = r.get("body").and_then(Value::as_str).unwrap_or("");
    let published_at = r
        .get("published_at")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    Ok(Release {
        version,
        tag,
        published_at,
        notes: changelog_from_release_body(body),
    })
}

/// Parse the first release out of `GET /repos/{repo}/releases?per_page=1`.
pub fn parse_release_json(body: &str) -> Result<Release, String> {
    let v: Value = serde_json::from_str(body).map_err(|e| format!("release list: {e}"))?;
    let arr = v
        .as_array()
        .ok_or_else(|| "release list was not an array".to_string())?;
    let first = arr
        .first()
        .ok_or_else(|| "no releases have been published yet".to_string())?;
    release_from_value(first)
}

/// The release notes are the changelog section, followed by `---` and the
/// installer instructions appended by the release workflow. Keep only the
/// changelog part.
pub fn changelog_from_release_body(body: &str) -> String {
    let mut lines: Vec<&str> = Vec::new();
    for line in body.lines() {
        if line.trim() == "---" {
            break;
        }
        lines.push(line);
    }
    while lines.first().is_some_and(|l| l.trim().is_empty()) {
        lines.remove(0);
    }
    while lines.last().is_some_and(|l| l.trim().is_empty()) {
        lines.pop();
    }
    lines.join("\n")
}

/// Extract `## [version]` from a Keep-a-Changelog `CHANGELOG.md` (fallback
/// when a release body has no notes).
pub fn changelog_section(md: &str, version: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    let mut inside = false;
    for line in md.lines() {
        let t = line.trim_end();
        if let Some(rest) = t.strip_prefix("## [") {
            if inside {
                break;
            }
            let name = rest.split(']').next().unwrap_or("");
            if name == version || name == format!("v{version}") {
                inside = true;
            }
            continue;
        }
        if inside && (t.starts_with("## ") || (t.starts_with('[') && t.contains("]: "))) {
            break;
        }
        if inside {
            out.push(t);
        }
    }
    while out.first().is_some_and(|l| l.trim().is_empty()) {
        out.remove(0);
    }
    while out.last().is_some_and(|l| l.trim().is_empty()) {
        out.pop();
    }
    out.join("\n")
}

/// Plain one-paragraph changelog teaser for the update-available popup.
pub fn changelog_preview(notes: &str, max_chars: usize) -> String {
    let mut plain = String::new();
    for line in notes.lines() {
        let t = line.trim();
        if t.is_empty() || t.chars().all(|ch| matches!(ch, '-' | '*' | '#' | '_')) {
            continue;
        }
        let t = t.trim_start_matches('#').trim();
        let t = t
            .strip_prefix("- ")
            .or_else(|| t.strip_prefix("* "))
            .unwrap_or(t);
        let cleaned = t.replace("**", "").replace(['`', '_'], "");
        if !plain.is_empty() {
            plain.push(' ');
        }
        plain.push_str(cleaned.trim());
        if plain.chars().count() >= max_chars {
            break;
        }
    }
    if plain.chars().count() > max_chars {
        let cut: String = plain.chars().take(max_chars).collect();
        format!("{}…", cut.trim_end())
    } else {
        plain
    }
}

// ---------------------------------------------------------------- SHA-256

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

struct Sha256 {
    state: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total: u64,
}

impl Sha256 {
    fn new() -> Self {
        Self {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            buf: [0; 64],
            buf_len: 0,
            total: 0,
        }
    }

    fn update(&mut self, mut data: &[u8]) {
        self.total = self.total.wrapping_add(data.len() as u64);
        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                let block = self.buf;
                self.compress(&block);
                self.buf_len = 0;
            }
        }
        while data.len() >= 64 {
            let (block, rest) = data.split_at(64);
            self.compress(block);
            data = rest;
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    fn finalize(mut self) -> [u8; 32] {
        let bit_len = self.total.wrapping_mul(8);
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 56 {
            for b in &mut self.buf[self.buf_len..] {
                *b = 0;
            }
            let block = self.buf;
            self.compress(&block);
            self.buf = [0; 64];
            self.buf_len = 0;
        }
        for b in &mut self.buf[self.buf_len..56] {
            *b = 0;
        }
        self.buf[56..].copy_from_slice(&bit_len.to_be_bytes());
        let block = self.buf;
        self.compress(&block);
        let mut out = [0u8; 32];
        for (i, word) in self.state.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
        }
        out
    }

    fn compress(&mut self, block: &[u8]) {
        let mut w = [0u32; 64];
        for (i, word) in w.iter_mut().take(16).enumerate() {
            let at = i * 4;
            *word = u32::from_be_bytes([block[at], block[at + 1], block[at + 2], block[at + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (slot, add) in self.state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *slot = slot.wrapping_add(add);
        }
    }
}

#[cfg(test)]
fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

fn sha256_file(path: &Path) -> io::Result<String> {
    let mut f = fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

// ---------------------------------------------------------------- network

fn tail_text(bytes: &[u8]) -> String {
    let s = String::from_utf8_lossy(bytes);
    let lines: Vec<&str> = s
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .rev()
        .take(3)
        .collect();
    lines.into_iter().rev().collect::<Vec<_>>().join(" ")
}

fn repo() -> Result<String, String> {
    let repo = std::env::var("WOT_REPO")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_REPO.to_string());
    let valid = repo.split('/').count() == 2
        && repo.split('/').all(|part| {
            !part.is_empty()
                && part
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'))
        });
    if !valid {
        return Err(format!("WOT_REPO '{repo}' must be owner/name"));
    }
    Ok(repo)
}

/// A helper program that never flashes a console window (the app itself has none on Windows).
fn quiet(program: impl AsRef<std::ffi::OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd
}

fn fetch(url: &str, dest: Option<&Path>) -> Result<Vec<u8>, String> {
    let mut errors: Vec<String> = Vec::new();
    // curl
    let mut cmd = quiet("curl");
    cmd.args(["-fsSL", "--retry", "2", "--connect-timeout", "15"]);
    if let Some(d) = dest {
        cmd.arg("-o").arg(d).arg(url);
    } else {
        cmd.arg(url);
    }
    match cmd.stdin(Stdio::null()).output() {
        Ok(o) if o.status.success() => {
            return Ok(if dest.is_some() { Vec::new() } else { o.stdout });
        }
        Ok(o) => errors.push(format!(
            "curl: {}",
            tail_text(if o.stderr.is_empty() {
                &o.stdout
            } else {
                &o.stderr
            })
        )),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => errors.push(format!("curl: {e}")),
    }
    // wget
    let mut cmd = quiet("wget");
    if let Some(d) = dest {
        cmd.args(["-q", "-O"]).arg(d).arg(url);
    } else {
        cmd.args(["-qO-", url]);
    }
    match cmd.stdin(Stdio::null()).output() {
        Ok(o) if o.status.success() => {
            return Ok(if dest.is_some() { Vec::new() } else { o.stdout });
        }
        Ok(o) => errors.push(format!(
            "wget: {}",
            tail_text(if o.stderr.is_empty() {
                &o.stdout
            } else {
                &o.stderr
            })
        )),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => errors.push(format!("wget: {e}")),
    }
    #[cfg(windows)]
    {
        let script = if dest.is_some() {
            "$ProgressPreference='SilentlyContinue'; Invoke-WebRequest -UseBasicParsing -Uri $env:WOT_URL -OutFile $env:WOT_DEST"
        } else {
            "$ProgressPreference='SilentlyContinue'; [Console]::OutputEncoding=[Text.UTF8Encoding]::new(); (Invoke-WebRequest -UseBasicParsing -Uri $env:WOT_URL).Content"
        };
        let mut cmd = quiet("powershell.exe");
        cmd.args([
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            script,
        ]);
        cmd.env("WOT_URL", url);
        if let Some(d) = dest {
            cmd.env("WOT_DEST", d);
        }
        match cmd.stdin(Stdio::null()).output() {
            Ok(o) if o.status.success() => {
                return Ok(if dest.is_some() { Vec::new() } else { o.stdout });
            }
            Ok(o) => errors.push(format!(
                "powershell: {}",
                tail_text(if o.stderr.is_empty() {
                    &o.stdout
                } else {
                    &o.stderr
                })
            )),
            Err(e) => errors.push(format!("powershell: {e}")),
        }
    }
    if let Some(d) = dest {
        let _ = fs::remove_file(d);
    }
    if errors.is_empty() {
        Err("no downloader available (install curl or wget)".into())
    } else {
        Err(errors.join("; "))
    }
}

fn http_get(url: &str) -> Result<String, String> {
    fetch(url, None).map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

fn http_download(url: &str, dest: &Path) -> Result<(), String> {
    fetch(url, Some(dest)).map(|_| ()).map_err(|e| {
        format!(
            "couldn't download {}: {e}",
            url.rsplit('/').next().unwrap_or(url)
        )
    })
}

fn base_url(repo: &str, tag: &str) -> String {
    std::env::var("WOT_BASE_URL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.trim_end_matches('/').to_string())
        .unwrap_or_else(|| format!("https://github.com/{repo}/releases/download/{tag}"))
}

/// Check the newest GitHub release (pre-releases included, newest first).
pub fn check_latest() -> Result<Release, String> {
    let repo = repo()?;
    let url = format!("https://api.github.com/repos/{repo}/releases?per_page=1");
    let body = http_get(&url)?;
    let mut rel = parse_release_json(&body)?;
    if rel.notes.trim().is_empty()
        && let Ok(md) = http_get(&format!(
            "https://raw.githubusercontent.com/{repo}/{}/CHANGELOG.md",
            rel.tag
        ))
    {
        rel.notes = changelog_section(&md, &rel.version);
    }
    Ok(rel)
}

// ---------------------------------------------------------------- assets / checksums

pub fn archive_ext() -> &'static str {
    if cfg!(windows) { "zip" } else { "tar.gz" }
}

pub fn cli_asset_name(tag: &str, target: &str) -> String {
    format!("sheys-wot-{tag}-{target}.{}", archive_ext())
}

pub fn desktop_asset_name(tag: &str, target: &str) -> String {
    format!("wot-desktop-{tag}-{target}.{}", archive_ext())
}

pub fn target_triple() -> Result<&'static str, String> {
    const TARGET: Option<&str> = if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some("aarch64-apple-darwin")
    } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
        Some("x86_64-apple-darwin")
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some("x86_64-unknown-linux-gnu")
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        Some("aarch64-unknown-linux-gnu")
    } else if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        Some("x86_64-pc-windows-msvc")
    } else {
        None
    };
    TARGET.ok_or_else(|| {
        format!(
            "no prebuilt app is published for {}/{}",
            std::env::consts::OS,
            std::env::consts::ARCH
        )
    })
}

pub fn parse_sha256sums(sums: &str, file: &str) -> Option<String> {
    for line in sums.lines() {
        let mut it = line.split_whitespace();
        let (Some(hash), Some(name)) = (it.next(), it.next()) else {
            continue;
        };
        if hash.len() == 64
            && hash.bytes().all(|b| b.is_ascii_hexdigit())
            && name.trim_start_matches('*') == file
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

fn exe_name(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

fn find_file(dir: &Path, name: &str, depth: u8) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    let mut dirs = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() && path.file_name().and_then(|n| n.to_str()) == Some(name) {
            return Some(path);
        }
        if depth > 0 && path.is_dir() {
            dirs.push(path);
        }
    }
    dirs.into_iter()
        .find_map(|d| find_file(&d, name, depth - 1))
}

fn extract(archive: &Path, dest: &Path) -> Result<(), String> {
    fs::create_dir_all(dest).map_err(|e| format!("couldn't create {}: {e}", dest.display()))?;
    #[cfg(windows)]
    let out = {
        use std::os::windows::process::CommandExt;
        let mut c = Command::new("powershell.exe");
        c.args([
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            "$ErrorActionPreference='Stop'; Expand-Archive -LiteralPath $env:WOT_ARCHIVE -DestinationPath $env:WOT_DEST -Force",
        ]);
        c.env("WOT_ARCHIVE", archive);
        c.env("WOT_DEST", dest);
        c.creation_flags(0x0800_0000);
        c.stdin(Stdio::null())
            .output()
            .map_err(|e| format!("couldn't unpack {}: {e}", archive.display()))?
    };
    #[cfg(not(windows))]
    let out = quiet("tar")
        .arg("-xzf")
        .arg(archive)
        .arg("-C")
        .arg(dest)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("couldn't unpack {}: {e}", archive.display()))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "couldn't unpack {}: {}",
            archive.display(),
            tail_text(&out.stderr)
        ))
    }
}

// ---------------------------------------------------------------- install targets

struct Targets {
    desktop: PathBuf,
    wot: PathBuf,
    wotd: PathBuf,
}

fn targets() -> Result<Targets, String> {
    let desktop = std::env::current_exe().map_err(|e| format!("couldn't locate this app: {e}"))?;
    let wotd = ipc::find_wotd().unwrap_or_else(|| ipc::bin_dir().join(exe_name("wotd")));
    let wot = wotd.with_file_name(exe_name("wot"));
    Ok(Targets { desktop, wot, wotd })
}

#[cfg(unix)]
fn stage_file(src: &Path, dest: &Path) -> Result<PathBuf, String> {
    use std::os::unix::fs::PermissionsExt;
    let parent = dest
        .parent()
        .ok_or_else(|| format!("{} has no parent directory", dest.display()))?;
    fs::create_dir_all(parent).map_err(|e| format!("couldn't create {}: {e}", parent.display()))?;
    let name = dest
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| format!("{} has no file name", dest.display()))?;
    let tmp = parent.join(format!(".{name}.update-{}", std::process::id()));
    let _ = fs::remove_file(&tmp);
    let result = fs::copy(src, &tmp)
        .and_then(|_| fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755)));
    if let Err(e) = result {
        let _ = fs::remove_file(&tmp);
        return Err(format!("couldn't prepare {}: {e}", dest.display()));
    }
    Ok(tmp)
}

#[cfg(unix)]
fn stop_daemon(wot: &Path) -> Result<(), String> {
    if !wot.is_file() {
        return Ok(());
    }
    let out = quiet(wot)
        .args(["daemon", "stop"])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("couldn't stop the daemon: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    let text = tail_text(if out.stderr.is_empty() {
        &out.stdout
    } else {
        &out.stderr
    });
    Err(format!("couldn't stop the daemon: {text}"))
}

#[cfg(unix)]
fn start_daemon(wot: &Path) -> Result<(), String> {
    let out = quiet(wot)
        .args(["daemon", "start"])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("couldn't start the daemon: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    let text = tail_text(if out.stderr.is_empty() {
        &out.stdout
    } else {
        &out.stderr
    });
    Err(format!("couldn't start the daemon: {text}"))
}

#[cfg(unix)]
fn install_unix(
    targets: &Targets,
    staged_wot: &Path,
    staged_wotd: &Path,
    staged_desktop: &Path,
    inbox: &Inbox,
    waker: &Waker,
) -> Result<Option<String>, String> {
    let pairs = [
        (staged_wot, targets.wot.as_path()),
        (staged_wotd, targets.wotd.as_path()),
        (staged_desktop, targets.desktop.as_path()),
    ];
    let mut temps: Vec<(PathBuf, PathBuf)> = Vec::new();
    for (src, dest) in pairs {
        match stage_file(src, dest) {
            Ok(tmp) => temps.push((tmp, dest.to_path_buf())),
            Err(e) => {
                for (tmp, _) in &temps {
                    let _ = fs::remove_file(tmp);
                }
                return Err(e);
            }
        }
    }
    if let Err(e) = stop_daemon(&targets.wot) {
        for (tmp, _) in &temps {
            let _ = fs::remove_file(tmp);
        }
        return Err(e);
    }
    for (i, (tmp, dest)) in temps.iter().enumerate() {
        if let Err(e) = fs::rename(tmp, dest) {
            for (left, _) in temps.iter().skip(i) {
                let _ = fs::remove_file(left);
            }
            return Err(format!("couldn't replace {}: {e}", dest.display()));
        }
    }
    push_stage(inbox, waker, "restarting_daemon");
    Ok(start_daemon(&targets.wot).err())
}

#[cfg(any(windows, test))]
fn ps_quote(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', "''"))
}

#[cfg(any(windows, test))]
#[allow(clippy::too_many_arguments)]
fn helper_script(
    pid: u32,
    wot: &Path,
    wotd: &Path,
    desktop: &Path,
    staged_wot: &Path,
    staged_wotd: &Path,
    staged_desktop: &Path,
    staging: &Path,
    log: &Path,
) -> String {
    let template = r#"$ErrorActionPreference = 'Stop'
$log = @LOG@
function Log([string]$m) { try { Add-Content -LiteralPath $log -Value ((Get-Date).ToString('o') + ' ' + $m) } catch {} }
try {
  try { Wait-Process -Id @PID@ -Timeout 60 -ErrorAction SilentlyContinue } catch {}
  Start-Sleep -Milliseconds 250
  $wot = @WOT@
  if (Test-Path -LiteralPath $wot) { try { & $wot daemon stop *> $null } catch {} }
  Start-Sleep -Milliseconds 300
  Copy-Item -LiteralPath @STAGED_WOT@ -Destination @WOT@ -Force
  Copy-Item -LiteralPath @STAGED_WOTD@ -Destination @WOTD@ -Force
  Copy-Item -LiteralPath @STAGED_DESKTOP@ -Destination @DESKTOP@ -Force
  Log 'binaries replaced'
  if (Test-Path -LiteralPath $wot) { try { & $wot daemon start *> $null } catch { Log ('daemon start failed: ' + $_.Exception.Message) } }
  Start-Process -FilePath @DESKTOP@
  Log 'relaunched'
} catch { Log ('error: ' + $_.Exception.Message) } finally {
  Remove-Item -LiteralPath @STAGING@ -Recurse -Force -ErrorAction SilentlyContinue
  Remove-Item -LiteralPath $PSCommandPath -Force -ErrorAction SilentlyContinue
}
"#;
    template
        .replace("@LOG@", &ps_quote(log))
        .replace("@PID@", &pid.to_string())
        .replace("@WOT@", &ps_quote(wot))
        .replace("@WOTD@", &ps_quote(wotd))
        .replace("@DESKTOP@", &ps_quote(desktop))
        .replace("@STAGED_WOT@", &ps_quote(staged_wot))
        .replace("@STAGED_WOTD@", &ps_quote(staged_wotd))
        .replace("@STAGED_DESKTOP@", &ps_quote(staged_desktop))
        .replace("@STAGING@", &ps_quote(staging))
}

#[cfg(windows)]
fn ensure_writable_dir(dir: &Path) -> Result<(), String> {
    let probe = dir.join(format!(".wot-update-probe-{}", std::process::id()));
    if let Err(e) = fs::create_dir_all(dir).and_then(|_| fs::write(&probe, b"")) {
        return Err(format!("{} isn't writable: {e}", dir.display()));
    }
    let _ = fs::remove_file(&probe);
    Ok(())
}

#[cfg(windows)]
fn install_windows(
    targets: &Targets,
    staged_wot: &Path,
    staged_wotd: &Path,
    staged_desktop: &Path,
    staging: &Path,
) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    for dir in [
        targets.desktop.parent(),
        targets.wot.parent(),
        targets.wotd.parent(),
    ]
    .into_iter()
    .flatten()
    {
        ensure_writable_dir(dir)?;
    }
    let updates_dir = staging
        .parent()
        .ok_or_else(|| "update staging has no parent".to_string())?;
    let helper = updates_dir.join(format!("apply-{}.ps1", std::process::id()));
    let log = updates_dir.join("update.log");
    let script = helper_script(
        std::process::id(),
        &targets.wot,
        &targets.wotd,
        &targets.desktop,
        staged_wot,
        staged_wotd,
        staged_desktop,
        staging,
        &log,
    );
    fs::write(&helper, script).map_err(|e| format!("couldn't write the update helper: {e}"))?;
    let mut cmd = Command::new("powershell.exe");
    cmd.args([
        "-NoProfile",
        "-ExecutionPolicy",
        "Bypass",
        "-WindowStyle",
        "Hidden",
        "-File",
    ])
    .arg(&helper);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW
    cmd.creation_flags(0x0000_0200 | 0x0800_0000);
    cmd.spawn()
        .map_err(|e| format!("couldn't start the update helper: {e}"))?;
    Ok(())
}

// ---------------------------------------------------------------- events / threads

fn push_event(inbox: &Inbox, waker: &Waker, v: Value) {
    crate::push_inbox(inbox, waker, v);
}

fn push_stage(inbox: &Inbox, waker: &Waker, state: &str) {
    push_event(inbox, waker, json!({ "type": "_update", "state": state }));
}

fn release_event(state: &str, rel: &Release) -> Value {
    json!({
        "type": "_update",
        "state": state,
        "version": rel.version,
        "tag": rel.tag,
        "published_at": rel.published_at,
        "notes": rel.notes,
    })
}

/// Run one update check and push the result to the UI inbox.
pub fn check_and_push(inbox: &Inbox, waker: &Waker) {
    match check_latest() {
        Ok(rel) => {
            if version_gt(&rel.version, APP_VERSION) {
                push_event(inbox, waker, release_event("available", &rel));
            } else {
                let mut rel = rel;
                if rel.version != APP_VERSION {
                    rel.notes.clear();
                }
                push_event(inbox, waker, release_event("up_to_date", &rel));
            }
        }
        Err(e) => push_event(
            inbox,
            waker,
            json!({ "type": "_update", "state": "check_failed", "message": e }),
        ),
    }
}

/// Background checker: one check after the window settles, then every 6 h.
pub fn spawn_background_checks(inbox: Inbox, waker: Waker) {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(2));
        loop {
            check_and_push(&inbox, &waker);
            std::thread::sleep(CHECK_INTERVAL);
        }
    });
}

/// Download, verify, unpack and install `rel`; pushes stage events to the UI.
pub fn install_and_push(rel: Release, inbox: &Inbox, waker: &Waker) {
    match run_install(&rel, inbox, waker) {
        Ok(message) => push_event(
            inbox,
            waker,
            json!({
                "type": "_update",
                "state": "installed",
                "version": rel.version,
                "message": message,
            }),
        ),
        Err(e) => push_event(
            inbox,
            waker,
            json!({
                "type": "_update",
                "state": "install_failed",
                "message": format!("Update failed: {e}"),
            }),
        ),
    }
}

fn run_install(rel: &Release, inbox: &Inbox, waker: &Waker) -> Result<String, String> {
    let repo = repo()?;
    let target = target_triple()?;
    let base = base_url(&repo, &rel.tag);
    let targets = targets()?;
    let staging = ipc::data_dir()
        .join("updates")
        .join(format!("staging-{}", std::process::id()));
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging)
        .map_err(|e| format!("couldn't create {}: {e}", staging.display()))?;
    let result = run_install_inner(rel, &base, target, &targets, &staging, inbox, waker);
    if result.is_err() {
        let _ = fs::remove_dir_all(&staging);
    }
    result
}

fn run_install_inner(
    rel: &Release,
    base: &str,
    target: &str,
    targets: &Targets,
    staging: &Path,
    inbox: &Inbox,
    waker: &Waker,
) -> Result<String, String> {
    push_stage(inbox, waker, "downloading");
    let sums_path = staging.join("SHA256SUMS");
    http_download(&format!("{base}/SHA256SUMS"), &sums_path)?;
    let sums =
        fs::read_to_string(&sums_path).map_err(|e| format!("couldn't read SHA256SUMS: {e}"))?;
    let cli_name = cli_asset_name(&rel.tag, target);
    let desktop_name = desktop_asset_name(&rel.tag, target);
    let cli_expect = parse_sha256sums(&sums, &cli_name)
        .ok_or_else(|| format!("release {} has no wot/wotd build for {target}", rel.version))?;
    let desktop_expect = parse_sha256sums(&sums, &desktop_name).ok_or_else(|| {
        format!(
            "release {} has no desktop app build for {target}",
            rel.version
        )
    })?;
    let cli_path = staging.join(&cli_name);
    let desktop_path = staging.join(&desktop_name);
    http_download(&format!("{base}/{cli_name}"), &cli_path)?;
    http_download(&format!("{base}/{desktop_name}"), &desktop_path)?;

    push_stage(inbox, waker, "verifying");
    let got = sha256_file(&cli_path).map_err(|e| format!("couldn't hash {cli_name}: {e}"))?;
    if got != cli_expect {
        return Err(format!("checksum mismatch for {cli_name}"));
    }
    let got =
        sha256_file(&desktop_path).map_err(|e| format!("couldn't hash {desktop_name}: {e}"))?;
    if got != desktop_expect {
        return Err(format!("checksum mismatch for {desktop_name}"));
    }
    let cli_dir = staging.join("cli");
    let desktop_dir = staging.join("desktop");
    extract(&cli_path, &cli_dir)?;
    extract(&desktop_path, &desktop_dir)?;
    let staged_wot = find_file(&cli_dir, &exe_name("wot"), 3)
        .ok_or_else(|| format!("{cli_name} did not contain {}", exe_name("wot")))?;
    let staged_wotd = find_file(&cli_dir, &exe_name("wotd"), 3)
        .ok_or_else(|| format!("{cli_name} did not contain {}", exe_name("wotd")))?;
    let staged_desktop = find_file(&desktop_dir, &exe_name("wot-desktop"), 3)
        .ok_or_else(|| format!("{desktop_name} did not contain {}", exe_name("wot-desktop")))?;

    push_stage(inbox, waker, "installing");
    #[cfg(unix)]
    {
        let note = install_unix(
            targets,
            &staged_wot,
            &staged_wotd,
            &staged_desktop,
            inbox,
            waker,
        )?;
        let _ = fs::remove_dir_all(staging);
        Ok(match note {
            None => format!(
                "Updated to v{} — daemon restarted; reopening the app…",
                rel.version
            ),
            Some(e) => format!(
                "Updated to v{} — reopening the app; the daemon will retry on reconnect ({e})",
                rel.version
            ),
        })
    }
    #[cfg(windows)]
    {
        install_windows(targets, &staged_wot, &staged_wotd, &staged_desktop, staging)?;
        Ok(format!(
            "Updated to v{} — restarting the daemon and reopening the app…",
            rel.version
        ))
    }
}

// ---------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_known_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        // Multi-block / streaming boundary (64-byte blocks, padding spill).
        let long = vec![b'a'; 1_000_000];
        assert_eq!(
            sha256_hex(&long),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
    }

    #[test]
    fn semver_precedence_handles_core_and_prerelease() {
        assert!(version_gt("0.2.0", "0.1.0-beta.2"));
        assert!(version_gt("0.1.0", "0.1.0-beta.2"));
        assert!(version_gt("0.1.0-beta.2", "0.1.0-beta.1"));
        assert!(version_gt("0.1.0-beta.10", "0.1.0-beta.2"));
        assert!(version_gt("v0.1.0", "v0.1.0-rc.1"));
        assert!(!version_gt("0.1.0-beta.2", "0.1.0-beta.2"));
        assert!(!version_gt("0.1.0-beta.1", "0.1.0-beta.2"));
        assert!(!version_gt("0.1.0", "0.1.0"));
        assert!(!version_gt("not-a-version", "0.1.0"));
        assert!(version_gt("1.0.0-rc.1", "1.0.0-beta.2"));
        assert!(version_gt("1.0.0-beta.2", "1.0.0-beta"));
    }

    #[test]
    fn parses_release_and_keeps_only_changelog_notes() {
        let body = json!([{
            "tag_name": "v0.2.0",
            "published_at": "2026-12-20T10:00:00Z",
            "body": "\n### Added\n\n- A shiny thing (#1)\n\n### Fixed\n\n- A bug (#2)\n\n---\n\n**Install** (macOS, Linux):\n\n```sh\ncurl ...\n```\n"
        }])
        .to_string();
        let rel = parse_release_json(&body).expect("release parses");
        assert_eq!(rel.version, "0.2.0");
        assert_eq!(rel.tag, "v0.2.0");
        assert_eq!(rel.published_at, "2026-12-20T10:00:00Z");
        assert!(rel.notes.starts_with("### Added"), "notes: {:?}", rel.notes);
        assert!(rel.notes.contains("- A bug (#2)"));
        assert!(!rel.notes.contains("Install"), "installer footer stripped");
        assert!(!rel.notes.contains("curl"));

        assert!(parse_release_json("[]").is_err());
        assert!(parse_release_json("{}").is_err());
        assert!(parse_release_json("not json").is_err());
        let bad_tag = json!([{"tag_name": "v../../evil"}]).to_string();
        assert!(parse_release_json(&bad_tag).is_err());
    }

    #[test]
    fn extracts_changelog_section_from_markdown() {
        let md = "# Changelog\n\n## [Unreleased]\n\n- future\n\n## [0.2.0] - 2026-12-20\n\n### Added\n\n- Shiny\n\n## [0.1.0] - 2026-12-01\n\n- old\n\n[Unreleased]: https://example/compare\n[0.2.0]: https://example/v0.2.0\n";
        let sec = changelog_section(md, "0.2.0");
        assert_eq!(sec, "### Added\n\n- Shiny");
        assert!(changelog_section(md, "9.9.9").is_empty());
    }

    #[test]
    fn changelog_preview_is_plain_and_bounded() {
        let notes = "## [0.2.0]\n\n### Added\n\n- **Desktop updates** page with `updater`\n- A second item\n";
        let preview = changelog_preview(notes, 40);
        assert!(preview.contains("Desktop updates"), "preview: {preview}");
        assert!(!preview.contains("**") && !preview.contains('`'));
        assert!(preview.chars().count() <= 41, "bounded: {preview}");
        assert!(preview.ends_with('…'));
    }

    #[test]
    fn parses_sha256sums_lines() {
        let hash = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let sums =
            format!("{hash}  wot-desktop-v1.0.0-x.tar.gz\n{hash} *sheys-wot-v1.0.0-x.tar.gz\n");
        assert_eq!(
            parse_sha256sums(&sums, "wot-desktop-v1.0.0-x.tar.gz"),
            Some(hash.to_string())
        );
        assert_eq!(
            parse_sha256sums(&sums, "sheys-wot-v1.0.0-x.tar.gz"),
            Some(hash.to_string())
        );
        assert_eq!(parse_sha256sums(&sums, "other.tar.gz"), None);
        assert_eq!(parse_sha256sums("bad line", "x"), None);
    }

    #[test]
    fn asset_names_follow_release_convention() {
        let tag = "v0.2.0";
        let target = "x86_64-unknown-linux-gnu";
        let ext = if cfg!(windows) { "zip" } else { "tar.gz" };
        assert_eq!(
            cli_asset_name(tag, target),
            format!("sheys-wot-v0.2.0-x86_64-unknown-linux-gnu.{ext}")
        );
        assert_eq!(
            desktop_asset_name(tag, target),
            format!("wot-desktop-v0.2.0-x86_64-unknown-linux-gnu.{ext}")
        );
    }

    #[test]
    fn find_file_walks_nested_archive_dirs() {
        let root = std::env::temp_dir().join(format!("wot-update-find-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let nested = root.join("archive-dir").join("inner");
        fs::create_dir_all(&nested).unwrap();
        fs::write(nested.join("wotd"), b"bin").unwrap();
        assert!(find_file(&root, "wotd", 3).is_some());
        assert!(find_file(&root, "missing", 3).is_none());
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn staged_replace_swaps_file_and_keeps_exec_bit() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("wot-update-stage-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let src = root.join("new");
        let dest = root.join("old");
        fs::write(&src, b"new-binary").unwrap();
        fs::write(&dest, b"old-binary").unwrap();
        let tmp = stage_file(&src, &dest).expect("stage");
        fs::rename(&tmp, &dest).expect("swap");
        assert_eq!(fs::read(&dest).unwrap(), b"new-binary");
        assert_eq!(
            fs::metadata(&dest).unwrap().permissions().mode() & 0o777,
            0o755
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn installs_verified_archives_swaps_binaries_and_restarts_daemon() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::os::unix::fs::PermissionsExt;
        use std::sync::atomic::{AtomicBool, Ordering};

        let root = std::env::temp_dir().join(format!("wot-update-e2e-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let serve = root.join("serve");
        let build = root.join("build");
        let apps = root.join("apps");
        let staging = root.join("staging");
        fs::create_dir_all(&serve).unwrap();
        fs::create_dir_all(&apps).unwrap();

        let tag = "v9.9.9";
        let target = target_triple().expect("supported target");
        let cli_name = cli_asset_name(tag, target);
        let desktop_name = desktop_asset_name(tag, target);
        let log = root.join("invocations.log");

        // Archive layout mirrors the release workflow: <asset>/<binary…>.
        let cli_root = build.join("cli").join(format!("sheys-wot-{tag}-{target}"));
        fs::create_dir_all(&cli_root).unwrap();
        let new_wot = format!(
            "#!/bin/sh\necho \"new wot: $*\" >> '{}'\nexit 0\n",
            log.display()
        );
        fs::write(cli_root.join("wot"), &new_wot).unwrap();
        fs::write(cli_root.join("wotd"), "new-wotd").unwrap();
        let desktop_root = build
            .join("desktop")
            .join(format!("wot-desktop-{tag}-{target}"));
        fs::create_dir_all(&desktop_root).unwrap();
        fs::write(desktop_root.join("wot-desktop"), "new-desktop").unwrap();

        let tar = |dir: &Path, member: &str, out: &Path| {
            let status = Command::new("tar")
                .arg("-czf")
                .arg(out)
                .arg("-C")
                .arg(dir)
                .arg(member)
                .status()
                .expect("run tar");
            assert!(status.success(), "tar failed for {member}");
        };
        tar(
            &build.join("cli"),
            &format!("sheys-wot-{tag}-{target}"),
            &serve.join(&cli_name),
        );
        tar(
            &build.join("desktop"),
            &format!("wot-desktop-{tag}-{target}"),
            &serve.join(&desktop_name),
        );
        let cli_hash = sha256_file(&serve.join(&cli_name)).unwrap();
        let desktop_hash = sha256_file(&serve.join(&desktop_name)).unwrap();
        let good_sums = format!("{cli_hash}  {cli_name}\n{desktop_hash}  {desktop_name}\n");
        let bad_sums = format!(
            "{}  {cli_name}\n{}  {desktop_name}\n",
            "0".repeat(64),
            "0".repeat(64)
        );
        fs::write(serve.join("SHA256SUMS"), &bad_sums).unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_srv = stop.clone();
        let serve_dir = serve.clone();
        let server = std::thread::spawn(move || {
            while !stop_srv.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        let mut req = Vec::new();
                        let mut buf = [0u8; 2048];
                        loop {
                            match stream.read(&mut buf) {
                                Ok(0) | Err(_) => break,
                                Ok(n) => {
                                    req.extend_from_slice(&buf[..n]);
                                    if req.windows(4).any(|w| w == b"\r\n\r\n") {
                                        break;
                                    }
                                }
                            }
                        }
                        let req = String::from_utf8_lossy(&req).into_owned();
                        let path = req
                            .lines()
                            .next()
                            .and_then(|l| l.split_whitespace().nth(1))
                            .unwrap_or("/")
                            .trim_start_matches('/');
                        let file = serve_dir.join(path);
                        let ok = !path.is_empty() && !path.contains("..") && file.is_file();
                        let body = if ok {
                            fs::read(&file).unwrap_or_default()
                        } else {
                            Vec::new()
                        };
                        let head = if ok {
                            format!(
                                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                body.len()
                            )
                        } else {
                            "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string()
                        };
                        let _ = stream.write_all(head.as_bytes());
                        let _ = stream.write_all(&body);
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });

        // Existing install: old wot logs stop, old binaries are replaced.
        let targets = Targets {
            desktop: apps.join("wot-desktop"),
            wot: apps.join("wot"),
            wotd: apps.join("wotd"),
        };
        let old_wot = format!(
            "#!/bin/sh\necho \"old wot: $*\" >> '{}'\nexit 0\n",
            log.display()
        );
        fs::write(&targets.wot, &old_wot).unwrap();
        fs::set_permissions(&targets.wot, fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(&targets.wotd, "old-wotd").unwrap();
        fs::write(&targets.desktop, "old-desktop").unwrap();

        let inbox: Inbox = Arc::new(Mutex::new(VecDeque::new()));
        let waker: Waker = Arc::new(|| {});
        let rel = Release {
            version: "9.9.9".to_string(),
            tag: tag.to_string(),
            published_at: "2026-12-20T10:00:00Z".to_string(),
            notes: String::new(),
        };
        let base = format!("http://{addr}");

        // Bad checksum: aborts before touching binaries or stopping the daemon.
        fs::create_dir_all(&staging).unwrap();
        let err = run_install_inner(&rel, &base, target, &targets, &staging, &inbox, &waker)
            .expect_err("checksum mismatch must fail");
        assert!(err.contains("checksum mismatch"), "err: {err}");
        assert_eq!(fs::read_to_string(&targets.wotd).unwrap(), "old-wotd");
        assert_eq!(fs::read_to_string(&targets.desktop).unwrap(), "old-desktop");
        assert!(!log.exists(), "daemon untouched on checksum failure");
        let _ = fs::remove_dir_all(&staging);

        // Correct checksums: full download -> verify -> unpack -> swap ->
        // stop old daemon -> start new daemon.
        fs::write(serve.join("SHA256SUMS"), &good_sums).unwrap();
        inbox.lock().unwrap().clear();
        fs::create_dir_all(&staging).unwrap();
        let note = run_install_inner(&rel, &base, target, &targets, &staging, &inbox, &waker)
            .expect("install succeeds");
        assert!(note.contains("Updated to v9.9.9"), "note: {note}");
        assert!(note.contains("daemon restarted"), "note: {note}");
        assert_eq!(fs::read_to_string(&targets.wotd).unwrap(), "new-wotd");
        assert_eq!(fs::read_to_string(&targets.desktop).unwrap(), "new-desktop");
        let replaced_wot = fs::read_to_string(&targets.wot).unwrap();
        assert!(
            replaced_wot.contains("new wot:"),
            "wot replaced: {replaced_wot}"
        );
        assert_eq!(
            fs::metadata(&targets.wot).unwrap().permissions().mode() & 0o111,
            0o111,
            "replaced binary stays executable"
        );
        let calls = fs::read_to_string(&log).unwrap();
        let lines: Vec<&str> = calls.lines().collect();
        assert_eq!(
            lines,
            ["old wot: daemon stop", "new wot: daemon start"],
            "daemon stopped before swap, restarted with the new wot"
        );
        assert!(!staging.exists(), "staging cleaned up");
        let states: Vec<String> = inbox
            .lock()
            .unwrap()
            .iter()
            .filter_map(|v| v.get("state").and_then(Value::as_str).map(str::to_string))
            .collect();
        assert_eq!(
            states,
            [
                "downloading",
                "verifying",
                "installing",
                "restarting_daemon"
            ]
        );

        stop.store(true, Ordering::SeqCst);
        server.join().unwrap();
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn helper_script_quotes_windows_paths() {
        let script = helper_script(
            42,
            Path::new("C:\\Users\\O'Brien\\wot.exe"),
            Path::new("C:\\Users\\O'Brien\\wotd.exe"),
            Path::new("C:\\Users\\O'Brien\\wot-desktop.exe"),
            Path::new("C:\\Temp\\staged\\wot.exe"),
            Path::new("C:\\Temp\\staged\\wotd.exe"),
            Path::new("C:\\Temp\\staged\\wot-desktop.exe"),
            Path::new("C:\\Temp\\staging"),
            Path::new("C:\\Temp\\update.log"),
        );
        assert!(
            script.contains("O''Brien"),
            "single quotes doubled: {script}"
        );
        assert!(script.contains("Wait-Process -Id 42"));
        assert!(script.contains("daemon stop"));
        assert!(script.contains("daemon start"));
        assert!(script.contains("Start-Process"));
        assert!(
            !script.contains("@LOG@")
                && !script.contains("@PID@")
                && !script.contains("@WOT@")
                && !script.contains("@DESKTOP@"),
            "all placeholders replaced: {script}"
        );
    }
}
