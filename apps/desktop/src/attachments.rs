//! Files on messages: picking, dropping and pasting them into the composer, their chips, and the
//! copies shown above sent and queued messages.
//!
//! Only paths travel: the daemon runs on this machine and copies the files itself. A send keeps
//! what it took from the composer until the daemon answers, so a refused message comes back.
use crate::*;
use rune::{ClipboardContent, FileDialogOptions, ImageCache, SurfaceFit};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(crate) const MAX_FILES: usize = 10;
pub(crate) const MAX_FILE_BYTES: u64 = 100 * 1024 * 1024;
/// Decoding a huge picture for a thumbnail is not worth the memory; it gets the icon.
const MAX_THUMB_BYTES: u64 = 25 * 1024 * 1024;
const NOTE_TTL: f64 = 6.0;

const CHIP_H: f32 = 48.0;
const CHIP_W: f32 = 220.0;
/// With the "Opens with tools" hint beside the type and size.
const CHIP_W_HINT: f32 = 312.0;
const CHIP_THUMB: f32 = 40.0;
/// Two rows of chips and a sliver of the third, so it is plain that there are more.
const CHIPS_MAX_H: f32 = 2.0 * CHIP_H + 32.0;
/// A sent picture's square preview.
const TILE: f32 = 112.0;
/// The drop panel sits this far inside the window's rounded surface, its corners concentric.
const OVERLAY_INSET: f32 = 8.0;

/// One file: in the composer `path` is the user's own file, in a message the daemon's copy.
#[derive(Clone, Debug, Default)]
pub(crate) struct Attachment {
    pub name: String,
    pub mime: String,
    pub size: u64,
    pub path: PathBuf,
    thumb: Thumb,
}

/// The decoded preview, made on first view and freed with the message it belongs to.
#[derive(Clone, Default)]
struct Thumb(Arc<OnceLock<rune::Image>>);

impl std::fmt::Debug for Thumb {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Thumb")
    }
}

#[derive(Default)]
pub(crate) struct AttachState {
    /// Files waiting in the composer.
    pub files: Vec<Attachment>,
    /// A file drag is over the chat.
    pub dragging: bool,
    /// Why the last file was not attached, and when that was first shown.
    note: Option<(String, Option<f64>)>,
    /// Sends the daemon has not answered yet, by request id.
    unanswered: Vec<Unanswered>,
}

impl AttachState {
    pub fn awaits(&self, req: &str) -> bool {
        self.unanswered.iter().any(|u| u.req == req)
    }
}

struct Unanswered {
    req: String,
    draft: TextEdit,
    files: Vec<Attachment>,
}

pub(crate) fn setup(s: &mut State, waker: Waker) {
    s.images = Some(ImageCache::new(waker));
}

pub(crate) fn image_cache(s: &State) -> Option<&ImageCache> {
    s.images.as_ref()
}

/// A press on `a`: a picture opens in the app beside the others in `files`, anything else in the
/// system's viewer.
fn opener(files: &[Attachment], a: &Attachment) -> impl Fn(&mut State, &mut Tx) + 'static {
    let images: Vec<PathBuf> = files
        .iter()
        .map(|f| f.path.clone())
        .filter(|p| lightbox::viewable(p))
        .collect();
    let path = a.path.clone();
    move |s: &mut State, tx: &mut Tx| match images.iter().position(|p| *p == path) {
        Some(i) => lightbox::open(s, images.clone(), i),
        None => open(s, tx, &path),
    }
}

// ------------------------------------------------------------ adding files

fn note(s: &mut State, text: String) {
    s.attach.note = Some((text, None));
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

/// Attach files to the draft, skipping ones already there; what can't be attached is said in
/// the composer.
pub(crate) fn add(s: &mut State, paths: &[PathBuf]) {
    let mut refused: Vec<String> = Vec::new();
    s.attach.note = None;
    for path in paths {
        if s.attach.files.iter().any(|f| f.path == *path) {
            continue;
        }
        if s.attach.files.len() >= MAX_FILES {
            refused.push(format!("You can attach up to {MAX_FILES} files."));
            break;
        }
        match inspect(path, MAX_FILE_BYTES) {
            Ok(file) => s.attach.files.push(file),
            Err(why) => refused.push(why),
        }
    }
    match refused.as_slice() {
        [] => {}
        [one] => note(s, one.clone()),
        [first, rest @ ..] => note(
            s,
            format!("{first} {} more could not be attached.", rest.len()),
        ),
    }
}

fn inspect(path: &Path, max_bytes: u64) -> Result<Attachment, String> {
    let name = file_name(path);
    let meta = std::fs::metadata(path).map_err(|_| format!("{name} can't be read."))?;
    if meta.is_dir() {
        return Err(format!("{name} is a folder. Only files can be attached."));
    }
    if !path.is_absolute() || !meta.is_file() {
        return Err(format!("{name} can't be attached."));
    }
    if meta.len() > max_bytes {
        return Err(format!("{name} is over {} MB.", max_bytes / (1024 * 1024)));
    }
    Ok(Attachment {
        name,
        size: meta.len(),
        path: path.to_path_buf(),
        ..Default::default()
    })
}

fn focus_composer(s: &mut State, tx: &mut Tx) {
    s.draft.focused = true;
    pane::focus(s, tx, "composer");
}

pub(crate) fn pick(_s: &mut State, tx: &mut Tx) {
    let options = FileDialogOptions {
        title: "Attach files".into(),
        confirm_label: Some("Attach".into()),
        ..Default::default()
    };
    let picked = pane::told(
        |s: &mut State, answer: Result<Option<Vec<PathBuf>>, _>, tx| match answer {
            Ok(Some(paths)) => {
                add(s, &paths);
                focus_composer(s, tx);
            }
            Ok(None) => {}
            Err(e) => note(s, format!("The file picker did not open: {e}")),
        },
    );
    tx.open_files(options, picked);
}

fn remove(s: &mut State, path: &Path) {
    s.attach.files.retain(|f| f.path != path);
    s.attach.note = None;
    discard_pasted(path);
}

/// Paste into the composer: copied files, else a copied picture. Returns whether it was taken;
/// text pastes as usual.
pub(crate) fn paste(s: &mut State, content: &ClipboardContent, _tx: &mut Tx) -> bool {
    if !content.files().is_empty() {
        add(s, content.files());
        return true;
    }
    // Spreadsheets and word processors put a picture of the text beside the text.
    if !content.text().trim().is_empty() {
        return false;
    }
    let Some(image) = content.image() else {
        return false;
    };
    match save_pasted(&pasted_dir(), image.png()) {
        Ok(path) => {
            add(s, std::slice::from_ref(&path));
            // Not taken (already at the limit): don't leave the copy behind.
            if !s.attach.files.iter().any(|f| f.path == path) {
                discard_pasted(&path);
            }
        }
        Err(e) => note(s, format!("The picture could not be pasted: {e}")),
    }
    true
}

/// A pasted picture has no file of its own, and the daemon needs one to copy.
fn pasted_dir() -> PathBuf {
    std::env::temp_dir().join("wot-pasted")
}

fn save_pasted(dir: &Path, png: &[u8]) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // Fails when the folder is someone else's (a shared /tmp).
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    // Sent ones are the daemon's by now; clear them out here rather than on a timer.
    let day = Duration::from_secs(24 * 3600);
    for old in std::fs::read_dir(dir)?.flatten() {
        let age = old.metadata().and_then(|m| m.modified());
        if age.is_ok_and(|t| t.elapsed().is_ok_and(|e| e > day)) {
            let _ = std::fs::remove_file(old.path());
        }
    }
    let path = dir.join(format!("Pasted image {}.png", now_ms()));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?;
    file.write_all(png)?;
    Ok(path)
}

fn discard_pasted(path: &Path) {
    if path.parent() == Some(pasted_dir().as_path()) {
        let _ = std::fs::remove_file(path);
    }
}

/// Retires the "could not attach" line; returns whether it went.
pub(crate) fn tick(s: &mut State, t: f64, tx: &mut Tx) -> bool {
    let Some((_, shown)) = &mut s.attach.note else {
        return false;
    };
    let since = *shown.get_or_insert(t);
    if t - since >= NOTE_TTL {
        s.attach.note = None;
        return true;
    }
    tx.wake_after(Duration::from_secs_f64(NOTE_TTL - (t - since)));
    false
}

// ------------------------------------------------------------ sending

/// Whether the draft's files can go out; says why when they can't.
pub(crate) fn sendable(s: &mut State) -> bool {
    // A refused message handed back onto a fuller draft can pass the limit.
    let ok = s.attach.files.len() <= MAX_FILES;
    if !ok {
        note(
            s,
            format!("You can attach up to {MAX_FILES} files. Remove some first."),
        );
    }
    ok
}

/// `op` with the files' paths, or untouched when there are none.
pub(crate) fn with_files(mut op: serde_json::Value, files: &[Attachment]) -> serde_json::Value {
    if !files.is_empty() {
        op["attachments"] = files
            .iter()
            .map(|f| serde_json::json!({ "path": f.path.to_string_lossy() }))
            .collect();
    }
    op
}

/// Remember the draft a request took, until [`answered`] or [`restore`].
pub(crate) fn hold(s: &mut State, req: &str, files: &[Attachment]) {
    let draft = s.draft.clone();
    s.attach.unanswered.push(Unanswered {
        req: req.to_string(),
        draft,
        files: files.to_vec(),
    });
}

/// The session a held message waited for exists: it now goes out as request `next`.
pub(crate) fn hand_over(
    s: &mut State,
    req: &str,
    next: &str,
    op: serde_json::Value,
) -> serde_json::Value {
    match s.attach.unanswered.iter_mut().find(|u| u.req == req) {
        Some(held) => {
            held.req = next.to_string();
            with_files(op, &held.files)
        }
        None => op,
    }
}

pub(crate) fn answered(s: &mut State, req: &str) {
    s.attach.unanswered.retain(|u| u.req != req);
}

/// The daemon refused this request: put its text and files back in the composer, after
/// anything written since.
pub(crate) fn restore(s: &mut State, req: &str) {
    let Some(i) = s.attach.unanswered.iter().position(|u| u.req == req) else {
        return;
    };
    let held = s.attach.unanswered.remove(i);
    if s.draft.text.trim().is_empty() {
        let focused = s.draft.focused;
        s.draft = held.draft;
        s.draft.focused = focused;
    } else if !held.draft.text.trim().is_empty() {
        let pills: Vec<_> = held
            .draft
            .pills()
            .map(|(r, id)| (r, id.to_string()))
            .collect();
        let text = serialize_draft_pills(&held.draft.text, &pills);
        let end = s.draft.text.len();
        s.draft.set_caret(end);
        s.draft.insert(&format!("\n{text}"));
    }
    for file in held.files {
        if !s.attach.files.iter().any(|f| f.path == file.path) {
            s.attach.files.push(file);
        }
    }
}

/// The connection went away with sends unanswered: hand them all back.
pub(crate) fn restore_all(s: &mut State) {
    while let Some(req) = s.attach.unanswered.first().map(|u| u.req.clone()) {
        restore(s, &req);
    }
}

pub(crate) fn reset(s: &mut State) {
    s.attach.files.clear();
    s.attach.unanswered.clear();
    s.attach.note = None;
}

/// `/undo`: the recalled message's files come back with its text.
pub(crate) fn recall(s: &mut State) {
    let Some(ses) = s.cur() else { return };
    let last = ses.items.iter().rev().find_map(|it| match it {
        Item::User { key, text, .. } if !activity::is_delivery(text) => Some(key),
        _ => None,
    });
    let files = last
        .and_then(|key| ses.attachments.get(key))
        .cloned()
        .unwrap_or_default();
    for file in files {
        let known = s.attach.files.iter().any(|f| f.path == file.path);
        if !known && file.path.is_absolute() {
            // A fresh preview: the composer's is smaller than the message's.
            s.attach.files.push(Attachment {
                thumb: Thumb::default(),
                ..file
            });
        }
    }
}

// ------------------------------------------------------------ messages

/// The `attachments` array of a message; anything without a name or path is skipped.
pub(crate) fn parse(v: &serde_json::Value) -> Vec<Attachment> {
    get(v, "attachments")
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|a| {
            let path = PathBuf::from(get_str(a, "path"));
            let mut name = get_str(a, "name");
            if name.is_empty() {
                name = file_name(&path);
            }
            (!name.is_empty()).then(|| Attachment {
                name,
                mime: get_str(a, "mime"),
                size: get(a, "size").as_u64().unwrap_or(0),
                path,
                ..Default::default()
            })
        })
        .collect()
}

/// Fold the files of a user message (event or snapshot row) under its item key.
pub(crate) fn record(ses: &mut Session, key: &str, message: &serde_json::Value) {
    set(ses, key, parse(message));
}

pub(crate) fn set(ses: &mut Session, key: &str, files: Vec<Attachment>) {
    if files.is_empty() {
        ses.attachments.remove(key);
    } else {
        ses.attachments.insert(key.to_string(), files);
    }
}

/// What to call a message that is only files.
pub(crate) fn summary(files: &[Attachment]) -> String {
    match files {
        [] => String::new(),
        [one] => one.name.clone(),
        many => format!("{} files", many.len()),
    }
}

// ------------------------------------------------------------ kinds

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Image,
    Video,
    Audio,
    Pdf,
    Text,
    Other,
}

fn extension(name: &str) -> String {
    Path::new(name)
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

pub(crate) fn kind(a: &Attachment) -> Kind {
    match a.mime.split('/').next().unwrap_or("") {
        "image" => return Kind::Image,
        "video" => return Kind::Video,
        "audio" => return Kind::Audio,
        "text" => return Kind::Text,
        _ if a.mime == "application/pdf" => return Kind::Pdf,
        _ => {}
    }
    match extension(&a.name).as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "heic" | "heif" | "avif" | "bmp" | "tif"
        | "tiff" | "svg" => Kind::Image,
        "mp4" | "mov" | "m4v" | "mkv" | "webm" | "avi" => Kind::Video,
        "mp3" | "m4a" | "wav" | "flac" | "aac" | "ogg" | "opus" => Kind::Audio,
        "pdf" => Kind::Pdf,
        "txt" | "md" | "doc" | "docx" | "rtf" | "odt" | "pages" | "csv" | "xls" | "xlsx"
        | "json" | "html" => Kind::Text,
        _ => Kind::Other,
    }
}

fn size_label(bytes: u64) -> String {
    const UNITS: [&str; 3] = ["KB", "MB", "GB"];
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    let mut n = bytes as f64 / 1000.0;
    let mut unit = 0;
    while n >= 999.5 && unit + 1 < UNITS.len() {
        n /= 1000.0;
        unit += 1;
    }
    if n < 9.95 {
        format!("{n:.1} {}", UNITS[unit])
    } else {
        format!("{n:.0} {}", UNITS[unit])
    }
}

/// `PNG · 1.2 MB`, leaving out what is not known.
pub(crate) fn meta_label(a: &Attachment) -> String {
    let ext = extension(&a.name).to_ascii_uppercase();
    let size = (a.size > 0 || a.mime.is_empty()).then(|| size_label(a.size));
    match (ext.is_empty() || ext.len() > 5, size) {
        (false, Some(size)) => format!("{ext} \u{b7} {size}"),
        (false, None) => ext,
        (true, size) => size.unwrap_or_else(|| "File".into()),
    }
}

/// The file's MIME type as the daemon would name it; "" when the extension says nothing. Pending
/// files have none yet, so it is read off the name.
fn mime(a: &Attachment) -> &str {
    if !a.mime.is_empty() {
        return &a.mime;
    }
    match extension(&a.name).as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "heic" => "image/heic",
        "heif" => "image/heif",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "tif" | "tiff" => "image/tiff",
        "svg" => "image/svg+xml",
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "avi" => "video/x-msvideo",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        "aac" => "audio/aac",
        "ogg" | "opus" => "audio/ogg",
        "pdf" => "application/pdf",
        _ => "",
    }
}

/// One spelling for types that go by several.
fn common_mime(mime: &str) -> String {
    let mime = mime.trim().to_ascii_lowercase().replace("/x-", "/");
    match mime.as_str() {
        "image/jpg" => "image/jpeg".into(),
        "audio/mp3" => "audio/mpeg".into(),
        "audio/m4a" => "audio/mp4".into(),
        "audio/wave" | "audio/vnd.wave" => "audio/wav".into(),
        "video/m4v" => "video/mp4".into(),
        "video/mov" => "video/quicktime".into(),
        _ => mime,
    }
}

/// Whether a model taking `types` sees this file as it is, rather than the wot's tools reading it.
fn model_takes(types: &[String], a: &Attachment) -> bool {
    let mime = common_mime(mime(a));
    types.iter().any(|t| {
        let t = common_mime(t);
        match t.strip_suffix("/*") {
            Some(family) => mime.split('/').next() == Some(family),
            None => !mime.is_empty() && t == mime,
        }
    })
}

/// What the model the next message goes to takes; `None` when the daemon has not said.
fn model_input_types(s: &State) -> Option<&[String]> {
    let (provider, model) = (active_provider(s), picker_chosen_model(s));
    let listed = s
        .providers
        .iter()
        .filter(|p| p.id == provider)
        .flat_map(|p| &p.models)
        .chain(s.models.iter().filter(|m| {
            // Rows without a provider are the default one's.
            m.provider.as_deref().unwrap_or(&provider) == provider
        }));
    listed
        .filter(|m| m.id == model)
        .find_map(|m| m.input_types.as_deref())
}

// ------------------------------------------------------------ opening

/// Files whose default "open" is to run them. Attachments are shown in the file manager instead
/// of started by a click in a chat.
fn runs_when_opened(path: &Path) -> bool {
    matches!(
        extension(&file_name(path)).as_str(),
        "" | "app"
            | "command"
            | "tool"
            | "sh"
            | "bash"
            | "zsh"
            | "fish"
            | "csh"
            | "ksh"
            | "run"
            | "workflow"
            | "scpt"
            | "scptd"
            | "applescript"
            | "terminal"
            | "action"
            | "pkg"
            | "mpkg"
            | "dmg"
            | "jar"
            | "jnlp"
            | "desktop"
            | "appimage"
            | "deb"
            | "rpm"
            | "fileloc"
            | "inetloc"
            | "webloc"
            | "mobileconfig"
            | "prefpane"
            | "shortcut"
            | "exe"
            | "com"
            | "bat"
            | "cmd"
            | "msi"
            | "msix"
            | "scr"
            | "pif"
            | "ps1"
            | "vbs"
            | "vbe"
            | "js"
            | "jse"
            | "wsf"
            | "wsh"
            | "hta"
            | "lnk"
            | "url"
            | "reg"
            | "cpl"
            | "py"
            | "pyw"
            | "rb"
            | "pl"
            | "php"
    )
}

/// `links::open` only takes web links, by design, so local files have their own way out.
pub(crate) fn open(s: &mut State, tx: &mut Tx, path: &Path) {
    if !path.is_absolute() || !path.exists() {
        set_error_note(s, format!("{} is no longer there.", file_name(path)));
        return;
    }
    let opened = if runs_when_opened(path) {
        tx.reveal_path(path)
    } else {
        tx.open_path(path)
    };
    if opened.is_err() {
        set_error_note(s, format!("{} can't be opened.", file_name(path)));
    }
}

// ------------------------------------------------------------ views

/// Lucide glyphs only this module draws (ISC, same form as `icons.rs`).
macro_rules! glyph {
    ($name:ident, $id:literal, $body:literal) => {
        static $name: rune::Icon = rune::Icon {
            name: $id,
            view: 24.0,
            body: concat!(
                r##"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">"##,
                $body,
                "</g>"
            ),
        };
    };
}
glyph!(
    PAPERCLIP,
    "lucide-paperclip",
    r##"<path d="m16 6-8.414 8.586a2 2 0 0 0 2.829 2.829l8.414-8.586a4 4 0 1 0-5.657-5.657l-8.379 8.551a6 6 0 1 0 8.485 8.485l8.379-8.551" />"##
);
glyph!(
    FILE,
    "lucide-file",
    r##"<path d="M6 22a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h8a2.4 2.4 0 0 1 1.704.706l3.588 3.588A2.4 2.4 0 0 1 20 8v12a2 2 0 0 1-2 2z" /><path d="M14 2v5a1 1 0 0 0 1 1h5" />"##
);
glyph!(
    FILE_TEXT,
    "lucide-file-text",
    r##"<path d="M6 22a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h8a2.4 2.4 0 0 1 1.704.706l3.588 3.588A2.4 2.4 0 0 1 20 8v12a2 2 0 0 1-2 2z" /><path d="M14 2v5a1 1 0 0 0 1 1h5" /><path d="M10 9H8" /><path d="M16 13H8" /><path d="M16 17H8" />"##
);
// Lucide has no PDF mark: its file outline with a solid label band.
glyph!(
    PDF,
    "wot-file-pdf",
    r##"<path d="M4 9V4a2 2 0 0 1 2-2h8a2.4 2.4 0 0 1 1.704.706l3.588 3.588A2.4 2.4 0 0 1 20 8v1" /><path d="M4 19v1a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-1" /><rect x="3" y="12" width="18" height="4" rx="1" fill="currentColor" />"##
);
glyph!(
    IMAGE,
    "lucide-image",
    r##"<rect width="18" height="18" x="3" y="3" rx="2" ry="2" /><circle cx="9" cy="9" r="2" /><path d="m21 15-3.086-3.086a2 2 0 0 0-2.828 0L6 21" />"##
);
glyph!(
    FILM,
    "lucide-film",
    r##"<rect width="18" height="18" x="3" y="3" rx="2" /><path d="M7 3v18" /><path d="M3 7.5h4" /><path d="M3 12h18" /><path d="M3 16.5h4" /><path d="M17 3v18" /><path d="M17 7.5h4" /><path d="M17 16.5h4" />"##
);
glyph!(
    MUSIC,
    "lucide-music",
    r##"<path d="M9 18V5l12-2v13" /><circle cx="6" cy="18" r="3" /><circle cx="18" cy="16" r="3" />"##
);

fn glyph(source: &'static rune::Icon, key: &str, size: f32, colour: &str) -> El {
    rune::icon(source, size)
        .key(key.to_string())
        .shrink()
        .color(c(colour))
        .a11y_hidden()
}

/// Whether this build can decode the file for a preview.
fn previews(a: &Attachment) -> bool {
    a.size <= MAX_THUMB_BYTES
        && a.path.is_absolute()
        && matches!(extension(&a.name).as_str(), "png" | "jpg" | "jpeg")
}

/// A square showing the picture, or the file-type icon while it decodes and when it can't.
pub(crate) fn preview(s: &State, a: &Attachment, key: &str, side: f32, radius: f32) -> El {
    let icon = match kind(a) {
        Kind::Image => &IMAGE,
        Kind::Video => &FILM,
        Kind::Audio => &MUSIC,
        Kind::Pdf => &PDF,
        Kind::Text => &FILE_TEXT,
        Kind::Other => &FILE,
    };
    let mut slot = el()
        .key(format!("{key}/preview"))
        .size(side, side)
        .shrink_by(0.0)
        .center()
        .radius(radius)
        .fill(c(BUBBLE_BOT))
        .child(glyph(icon, &format!("{key}/icon"), 18.0, TEXT2));
    if let Some(cache) = s.images.as_ref().filter(|_| previews(a)) {
        // Decoded at this size on Rune's decoder threads; the element repaints when it is ready.
        let image = a
            .thumb
            .0
            .get_or_init(|| cache.file_resized(&a.path, [side, side], 2.0, SurfaceFit::Fill));
        slot = slot.child(
            el().key(format!("{key}/image"))
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .radius(radius)
                .border(1.0, c(BORDER2))
                .pixels_fit(image.pixels(), SurfaceFit::Fill),
        );
    }
    slot
}

/// Icon or picture, name, and type with size. Pressing it opens the file; `files` are its
/// neighbours.
///
/// `tools` names the wot that will have to open the file itself because its model can't view it.
fn chip(s: &State, files: &[Attachment], a: &Attachment, key: &str, tools: Option<&str>) -> El {
    let mut label = format!("Open {}", a.name);
    let mut help = label.clone();
    let mut meta = meta_label(a);
    if let Some(wot) = tools {
        let why = format!(
            "This model can't view this file directly, so {wot} will open it with its tools."
        );
        label = format!("{label}. {why}");
        help = format!("{help}\n{why}");
        meta.push_str(" \u{b7} Opens with tools");
    }
    row()
        .key(key.to_string())
        .role("button")
        .label(label)
        .help(help)
        .w(if tools.is_some() { CHIP_W_HINT } else { CHIP_W })
        .max_w_full()
        .h(chip_h())
        .px(4.0)
        .py(4.0)
        .gap(8.0)
        .center_y()
        .radius(R_CARD)
        .fill(c(SURFACE2))
        .border(1.0, c(BORDER2))
        .hover_fill(c(BUBBLE_BOT))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .preserve_focus_on_press(true)
        .on_press(pane::press_tx(opener(files, a)))
        .child(preview(s, a, key, CHIP_THUMB, 8.0))
        .child(
            col()
                .key(format!("{key}/text"))
                .pr(6.0)
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .child(
                    text(a.name.clone())
                        .key(format!("{key}/name"))
                        .font(body_lh(13.0, 500.0, 18.0))
                        .color(c(TEXT))
                        .truncate(),
                )
                .child(
                    text(meta)
                        .key(format!("{key}/meta"))
                        .font(body_lh(13.0, 400.0, 18.0))
                        .color(c(TEXT3))
                        .truncate(),
                ),
        )
}

fn remove_button(a: &Attachment, key: &str) -> El {
    let path = a.path.clone();
    let label = format!("Remove {}", a.name);
    el().key(format!("{key}/remove"))
        .role("button")
        .label(label.clone())
        .help(label)
        .help_above()
        .size(28.0, 28.0)
        .shrink_by(0.0)
        .mr(2.0)
        .center()
        .radius(R_CHIP)
        .hover_fill(c(BORDER3))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .preserve_focus_on_press(true)
        .on_press(pane::press(move |st: &mut State| remove(st, &path)))
        .child(icons::icon(
            &format!("{key}/remove-icon"),
            icons::Icon::X,
            14.0,
            c(TEXT2),
        ))
}

/// What [`strip`] adds to the composer's height (two rows of chips, then it scrolls).
fn chip_h() -> f32 {
    CHIP_H * theme::text_scale()
}

fn chips_max_h() -> f32 {
    CHIPS_MAX_H * theme::text_scale()
}

pub(crate) fn strip_height(s: &State) -> f32 {
    let k = theme::text_scale();
    let chips = match s.attach.files.len() {
        0 => 0.0,
        1..=2 => chip_h() + 8.0,
        _ => chips_max_h() + 8.0,
    };
    chips
        + if s.attach.note.is_some() {
            28.0 * k
        } else {
            0.0
        }
}

/// The files waiting in the composer, and why the last one is not among them.
pub(crate) fn strip(s: &State) -> Option<El> {
    if s.attach.files.is_empty() && s.attach.note.is_none() {
        return None;
    }
    let mut strip = col().key("attach-strip").w_full().gap(8.0);
    if !s.attach.files.is_empty() {
        let mut chips = row().key("attach-chips").w_full().flex_wrap().gap(8.0);
        let types = model_input_types(s);
        let wot = s.bot_label(&s.display_bot());
        for a in &s.attach.files {
            let tools = types
                .is_some_and(|t| !model_takes(t, a))
                .then_some(wot.as_str());
            let key = format!("attach/{}", a.path.display());
            chips = chips.child(
                chip(s, &s.attach.files, a, &key, tools)
                    .help_above()
                    .transition(enter_snap())
                    .enter_in_instant()
                    .child(remove_button(a, &key)),
            );
        }
        strip = strip.child(
            col()
                .key("attach-scroll")
                .w_full()
                .max_h(chips_max_h())
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(chips),
        );
    }
    if let Some((why, _)) = &s.attach.note {
        strip = strip.child(
            row()
                .key("attach-note")
                .w_full()
                .h(20.0)
                .px(6.0)
                .gap(8.0)
                .center_y()
                .transition(enter_snap())
                .enter_in_instant()
                .child(
                    el().key("attach-note-dot")
                        .size(6.0, 6.0)
                        .shrink_by(0.0)
                        .radius(3.0)
                        .fill(c(AMBER)),
                )
                .child(
                    text(why.clone())
                        .key("attach-note-text")
                        .font(body(13.0, 400.0))
                        .color(c(TEXT2))
                        .shrink()
                        .min_w(0.0)
                        .truncate(),
                ),
        );
    }
    Some(strip)
}

/// A sent message with its files above the bubble; no bubble when it is only files.
pub(crate) fn above_bubble(
    s: &State,
    ses: &Session,
    key: &str,
    bubble: El,
    has_bubble: bool,
) -> El {
    let Some(files) = ses.attachments.get(key) else {
        return bubble;
    };
    let mut strip = row()
        .key(format!("files/{key}"))
        .flex_wrap()
        .justify_end()
        .gap(8.0)
        .max_w(USER_BUBBLE_MAX_W)
        .transition(enter_rise())
        .enter_in_instant();
    for (i, a) in files.iter().enumerate() {
        let id = format!("file/{key}/{i}");
        strip = strip.child(if kind(a) == Kind::Image && previews(a) {
            preview(s, a, &id, TILE, 14.0)
                .key(id)
                .role("button")
                .label(format!("Open {}", a.name))
                .help(format!("Open {}", a.name))
                .press_scale(0.97)
                .token_press_motion(motion::INSTANT, motion::SNAP)
                .on_press(pane::press_tx(opener(files, a)))
        } else {
            chip(s, files, a, &id, None)
        });
    }
    let out = col()
        .key(format!("files-wrap/{key}"))
        .items_end()
        .gap(6.0)
        .child(strip);
    if has_bubble { out.child(bubble) } else { out }
}

/// The files of a queued message, above its row.
pub(crate) fn queued(s: &State, q: &QueuedMsg) -> Option<El> {
    if q.attachments.is_empty() {
        return None;
    }
    let mut chips = row()
        .key(format!("queue-files/{}", q.id))
        .w_full()
        .max_w(720.0)
        .flex_wrap()
        .gap(6.0);
    for (i, a) in q.attachments.iter().enumerate() {
        let key = format!("queue-file/{}/{i}", q.id);
        chips = chips.child(chip(s, &q.attachments, a, &key, None).help_above());
    }
    Some(
        row()
            .key(format!("queue-files-centre/{}", q.id))
            .w_full()
            .center()
            .child(chips),
    )
}

/// Makes the chat column take dropped files, with an overlay while they are over it.
pub(crate) fn drop_target(s: &State, main: El) -> El {
    let main = main
        .on_drop_files(pane::given(
            |st: &mut State, files: &[PathBuf], tx: &mut Tx| {
                st.attach.dragging = false;
                add(st, files);
                focus_composer(st, tx);
            },
        ))
        .on_drop_hover(pane::told(|st: &mut State, over, _tx: &mut Tx| {
            st.attach.dragging = over;
        }));
    if !s.attach.dragging {
        return main;
    }
    main.child(
        el().key("drop-overlay")
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .px(OVERLAY_INSET)
            .py(OVERLAY_INSET)
            .fill(c("#0a0a0acc"))
            .transition(Transition::opacity().springs(motion::pair::SNAP))
            .enter_in_instant()
            .child(
                col()
                    .key("drop-overlay-card")
                    .w_full()
                    .h_full()
                    .center()
                    .gap(12.0)
                    .radius(shell::SURFACE_RADIUS - OVERLAY_INSET)
                    .fill(c("#1e1e1ecc"))
                    .border(1.5, c(TEXT3))
                    .child(glyph(&PAPERCLIP, "drop-overlay-icon", 28.0, TEXT))
                    .child(
                        text("Drop files to attach")
                            .key("drop-overlay-text")
                            .font(body(15.0, 600.0))
                            .color(c(TEXT)),
                    ),
            ),
    )
}

// ------------------------------------------------------------ `--snap` scenes

pub(crate) fn sample(name: &str, size: u64) -> Attachment {
    Attachment {
        name: name.into(),
        size,
        path: Path::new("/demo").join(name),
        ..Default::default()
    }
}

/// A picture from `demo/`, from the repository root or the app's folder.
pub(crate) fn sample_picture() -> Attachment {
    let here = std::env::current_dir().unwrap_or_default();
    let path = ["apps/desktop/demo/launch.png", "demo/launch.png"]
        .iter()
        .map(|p| here.join(p))
        .find(|p| p.exists())
        .unwrap_or_default();
    Attachment {
        path,
        ..sample("launch.png", 412_000)
    }
}

/// Two files and a line of text, in an empty chat.
pub(crate) fn scene(s: &mut State) {
    s.attach.files = vec![sample_picture(), sample("Launch brief.pdf", 1_840_000)];
    s.draft.replace_text("Does the brief match the screenshot?");
    s.draft.focused = true;
}

/// Every kind of file, for a model that only takes pictures.
pub(crate) fn many_scene(s: &mut State) {
    let entry = ModelEntry {
        id: picker_chosen_model(s),
        provider: Some(active_provider(s)),
        input_types: Some(vec!["image/png".into(), "image/jpeg".into()]),
        ..Default::default()
    };
    s.models.insert(0, entry);
    s.attach.files = vec![
        sample_picture(),
        sample("Walkthrough final cut.mp4", 48_200_000),
        sample("Standup recording.m4a", 6_120_000),
        sample("Launch brief.pdf", 1_840_000),
    ];
    note(
        s,
        "Screenshots is a folder. Only files can be attached.".into(),
    );
    s.draft.focused = true;
}

/// Files in the composer under the activity panel and a queued message that has one too.
pub(crate) fn activity_scene(s: &mut State) {
    activity::scene(s, false, false);
    if let Some(ses) = s.session_mut("demo-launch") {
        ses.queue = vec![QueuedMsg {
            id: "q1".into(),
            text: "use these numbers instead".into(),
            attachments: vec![sample("counts.csv", 18_400)],
        }];
    }
    s.attach.files = vec![sample_picture()];
}

/// Sent messages: a picture with a document and text, then a file alone.
pub(crate) fn sent_scene(s: &mut State) {
    s.sel = Sel::Session("demo-launch".into());
    let Some(ses) = s.session_mut("demo-launch") else {
        return;
    };
    ses.approvals.clear();
    for (turn, text, files) in [
        (
            "files-1",
            "Does the brief match the screenshot?",
            vec![sample_picture(), sample("Launch brief.pdf", 1_840_000)],
        ),
        (
            "files-2",
            "",
            vec![sample("Walkthrough final cut.mp4", 48_200_000)],
        ),
    ] {
        let key = format!("msg/{turn}");
        set(ses, &key, files);
        ses.items.push(Item::User {
            key,
            turn: turn.into(),
            text: text.into(),
            reactions: Vec::new(),
        });
    }
    ses.rebuild_item_index();
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};
    use serde_json::json;
    use std::io::{BufRead, BufReader};

    /// A folder of its own for one test, removed when it ends.
    struct Dir(PathBuf);
    impl Dir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("wot-att-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
        fn file(&self, name: &str) -> PathBuf {
            let path = self.0.join(name);
            std::fs::write(&path, b"hello").unwrap();
            path
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// State talking to a fake daemon; the reader sees every line it is sent.
    fn online(sel: Sel) -> (State, BufReader<crate::ipc::Stream>) {
        let mut s = demo_state();
        let (mine, peer) = crate::ipc::stream_pair();
        peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        *s.writer.lock().unwrap() = Some(mine);
        s.demo = false;
        s.connected = true;
        s.sel = sel;
        (s, BufReader::new(peer))
    }

    fn sent(peer: &mut BufReader<crate::ipc::Stream>) -> serde_json::Value {
        let mut line = String::new();
        peer.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    fn launch() -> Sel {
        Sel::Session("demo-launch".into())
    }

    fn names(s: &State) -> Vec<&str> {
        s.attach.files.iter().map(|f| f.name.as_str()).collect()
    }

    fn note_text(s: &State) -> &str {
        s.attach.note.as_ref().map_or("", |(text, _)| text)
    }

    fn refuse(s: &mut State, req: &serde_json::Value) {
        apply_message(
            s,
            &json!({"type":"error","req_id":req["req_id"],"message":"no such file"}),
        );
    }

    fn rt() -> Runtime<State> {
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut r = Runtime::new(demo_state(), view, (1280.0, 800.0), env);
        r.poll = Some(poll);
        r
    }

    fn frames(r: &mut Runtime<State>) {
        for _ in 0..20 {
            r.frame(1.0 / 60.0);
        }
    }

    fn element(r: &Runtime<State>, key: &str) -> Option<[f32; 4]> {
        r.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .map(|e| e.rect)
    }

    fn label_of(r: &Runtime<State>, key: &str) -> Option<String> {
        r.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .and_then(|e| e.text.clone())
    }

    #[test]
    fn adding_skips_repeats_and_refuses_folders_and_missing_files() {
        let dir = Dir::new("add");
        let (a, b) = (dir.file("a.txt"), dir.file("b.png"));
        let mut s = demo_state();
        add(&mut s, &[a.clone(), b, a.clone()]);
        add(&mut s, &[a]);
        assert_eq!(names(&s), ["a.txt", "b.png"]);
        assert_eq!(s.attach.files[0].size, 5);
        assert_eq!(note_text(&s), "");
        add(&mut s, std::slice::from_ref(&dir.0));
        assert!(note_text(&s).ends_with("is a folder. Only files can be attached."));
        add(&mut s, &[dir.0.join("gone.txt")]);
        assert_eq!(note_text(&s), "gone.txt can't be read.");
        assert_eq!(s.attach.files.len(), 2, "refused files are not added");
    }

    #[test]
    fn adding_stops_at_the_limits() {
        let dir = Dir::new("limits");
        let many: Vec<PathBuf> = (0..12).map(|i| dir.file(&format!("{i}.txt"))).collect();
        let mut s = demo_state();
        add(&mut s, &many);
        assert_eq!(s.attach.files.len(), MAX_FILES);
        assert_eq!(note_text(&s), "You can attach up to 10 files.");
        // Sparse: 100 MB and a byte without writing it.
        let big = dir.0.join("big.mov");
        let file = std::fs::File::create(&big).unwrap();
        file.set_len(MAX_FILE_BYTES).unwrap();
        assert!(inspect(&big, MAX_FILE_BYTES).is_ok(), "exactly the limit");
        file.set_len(MAX_FILE_BYTES + 1).unwrap();
        assert_eq!(
            inspect(&big, MAX_FILE_BYTES).unwrap_err(),
            "big.mov is over 100 MB."
        );
    }

    #[test]
    fn the_note_retires_itself() {
        let mut s = demo_state();
        let mut tx = Tx::default();
        note(&mut s, "x".into());
        assert!(!tick(&mut s, 10.0, &mut tx));
        assert!(!tick(&mut s, 12.0, &mut tx));
        assert!(tick(&mut s, 10.0 + NOTE_TTL, &mut tx));
        assert!(s.attach.note.is_none());
    }

    #[test]
    fn send_message_carries_paths_and_comes_back_when_refused() {
        let dir = Dir::new("send");
        let (mut s, mut peer) = online(launch());
        let path = dir.file("a.png");
        add(&mut s, std::slice::from_ref(&path));
        s.draft.replace_text("look");
        send_current(&mut s, &mut Tx::default());
        let op = sent(&mut peer);
        assert_eq!(op["op"]["type"], "send_message");
        assert_eq!(op["op"]["text"], "look");
        assert_eq!(op["op"]["attachments"], json!([{ "path": path }]));
        assert!(s.draft.text.is_empty() && s.attach.files.is_empty());
        refuse(&mut s, &op);
        assert_eq!(s.draft.text, "look");
        assert_eq!(names(&s), ["a.png"]);
        assert_eq!(s.error_note, "no such file");
    }

    #[test]
    fn files_alone_can_be_sent_and_an_ack_lets_them_go() {
        let dir = Dir::new("alone");
        let (mut s, mut peer) = online(launch());
        add(&mut s, &[dir.file("a.pdf")]);
        send_current(&mut s, &mut Tx::default());
        let op = sent(&mut peer);
        assert_eq!(op["op"]["text"], "");
        assert_eq!(op["op"]["attachments"].as_array().unwrap().len(), 1);
        apply_message(&mut s, &json!({"type":"ack","req_id":op["req_id"]}));
        assert!(s.attach.unanswered.is_empty());
        refuse(&mut s, &op);
        assert!(s.attach.files.is_empty(), "already accepted");
    }

    #[test]
    fn a_message_without_files_has_no_attachments_key() {
        let (mut s, mut peer) = online(launch());
        s.draft.replace_text("hi");
        send_current(&mut s, &mut Tx::default());
        assert!(sent(&mut peer)["op"].get("attachments").is_none());
        send_current(&mut s, &mut Tx::default());
        assert!(
            s.attach.unanswered.len() == 1,
            "an empty draft sends nothing"
        );
    }

    #[test]
    fn start_chat_carries_files_and_a_refusal_joins_a_newer_draft() {
        let dir = Dir::new("start");
        let (mut s, mut peer) = online(Sel::Draft);
        s.draft_persistent = false;
        add(&mut s, &[dir.file("a.png")]);
        s.draft.replace_text("first");
        send_current(&mut s, &mut Tx::default());
        let op = sent(&mut peer);
        assert_eq!(op["op"]["type"], "start_chat");
        assert_eq!(op["op"]["attachments"].as_array().unwrap().len(), 1);
        s.draft.replace_text("newer");
        add(&mut s, &[dir.file("b.png")]);
        refuse(&mut s, &op);
        assert_eq!(s.draft.text, "newer\nfirst");
        assert_eq!(names(&s), ["b.png", "a.png"]);
    }

    #[test]
    fn first_message_to_a_wot_keeps_its_files_through_both_requests() {
        let dir = Dir::new("persistent");
        // Refused at the first step, at the second, and accepted.
        for fail_at in [1, 2, 3] {
            let (mut s, mut peer) = online(Sel::Draft);
            s.draft_bot = "data-bot".into();
            s.draft_persistent = true;
            add(&mut s, &[dir.file("a.png")]);
            s.draft.replace_text("numbers");
            send_current(&mut s, &mut Tx::default());
            let create = sent(&mut peer);
            assert_eq!(create["op"]["type"], "create_session");
            assert!(create["op"].get("attachments").is_none());
            if fail_at == 1 {
                refuse(&mut s, &create);
            } else {
                apply_message(
                    &mut s,
                    &json!({"type":"session_created","req_id":create["req_id"],"session":"main-9"}),
                );
                let send = loop {
                    let op = sent(&mut peer);
                    if op["op"]["type"] == "send_message" {
                        break op;
                    }
                };
                assert_eq!(send["op"]["text"], "numbers");
                assert_eq!(send["op"]["attachments"].as_array().unwrap().len(), 1);
                if fail_at == 3 {
                    apply_message(&mut s, &json!({"type":"ack","req_id":send["req_id"]}));
                    assert!(s.attach.unanswered.is_empty() && s.attach.files.is_empty());
                    continue;
                }
                refuse(&mut s, &send);
            }
            assert_eq!(s.draft.text, "numbers", "refused at step {fail_at}");
            assert_eq!(names(&s), ["a.png"], "refused at step {fail_at}");
            assert!(s.pending_persistent_send.is_none());
        }
    }

    #[test]
    fn a_message_that_cannot_leave_stays_in_the_composer() {
        let dir = Dir::new("offline");
        let (mut s, _peer) = online(launch());
        *s.writer.lock().unwrap() = None;
        add(&mut s, &[dir.file("a.png")]);
        s.draft.replace_text("look");
        send_current(&mut s, &mut Tx::default());
        assert_eq!(s.draft.text, "look");
        assert_eq!(names(&s), ["a.png"]);
        assert!(!s.error_note.is_empty());
    }

    #[test]
    fn slash_commands_leave_the_files_alone() {
        let dir = Dir::new("slash");
        let (mut s, _peer) = online(launch());
        add(&mut s, &[dir.file("a.png")]);
        for command in ["/models", "/usage", "/compact", "/compact the numbers"] {
            s.draft.replace_text(command);
            send_current(&mut s, &mut Tx::default());
            assert_eq!(names(&s), ["a.png"], "{command}");
            assert!(s.draft.text.is_empty(), "{command} ran");
        }
    }

    #[test]
    fn events_and_snapshots_fold_attachments() {
        let files = json!([
            {"name":"a.png","mime":"image/png","size":12345,"path":"/data/a.png"},
            {"path":"/data/b.pdf"},
            {"mime":"odd"}, 7
        ]);
        let (mut s, _peer) = online(launch());
        let seq = s.cur().unwrap().seq;
        apply_message(
            &mut s,
            &json!({"type":"delta","seq":seq+1,"session":"demo-launch","event":
                {"type":"user_message","turn":"t9","text":"","attachments":files}}),
        );
        apply_message(
            &mut s,
            &json!({"type":"delta","seq":seq+2,"session":"demo-launch","event":
                {"type":"message_queued","id":"q9","text":"later","attachments":files}}),
        );
        let ses = s.cur().unwrap();
        let got = &ses.attachments["msg/t9"];
        assert_eq!(got.len(), 2, "rows without a name or path are skipped");
        assert_eq!((got[0].name.as_str(), got[0].size), ("a.png", 12345));
        assert_eq!(got[1].name, "b.pdf");
        assert_eq!(ses.queue.last().unwrap().attachments.len(), 2);

        apply_message(
            &mut s,
            &json!({"type":"snapshot","session":{"id":"demo-launch","bot":"launch-bot",
                "status":"idle","last_seq":90,
                "messages":[{"role":"user","turn":"t1","text":"see","attachments":files},
                            {"role":"user","turn":"t2","text":"plain"}],
                "queue":[{"id":"q1","text":"","attachments":files}]}}),
        );
        let ses = s.cur().unwrap();
        assert_eq!(ses.attachments.len(), 1, "{:?}", ses.attachments.keys());
        assert_eq!(ses.attachments.values().next().unwrap().len(), 2);
        assert_eq!(ses.queue[0].attachments.len(), 2);
    }

    #[test]
    fn hint_only_when_the_model_lists_other_types() {
        let types = |t: &[&str]| t.iter().map(|t| t.to_string()).collect::<Vec<_>>();
        let file = |name: &str| sample(name, 1);
        let t = types(&[
            "image/png",
            "image/jpeg",
            "audio/mp3",
            "audio/x-wav",
            "video/*",
        ]);
        for (name, takes) in [
            ("a.png", true),
            ("a.JPG", true),
            ("a.mp3", true),
            ("a.wav", true),
            ("a.mov", true),
            ("a.pdf", false),
            ("a.gif", false),
            ("a.zip", false),
            ("Makefile", false),
        ] {
            assert_eq!(model_takes(&t, &file(name)), takes, "{name}");
        }

        let mut r = rt();
        let chosen = picker_chosen_model(&r.state);
        r.state.attach.files = vec![file("a.pdf")];
        frames(&mut r);
        let key = format!("attach/{}/meta", file("a.pdf").path.display());
        let meta = |r: &Runtime<State>| label_of(r, &key).unwrap();
        assert_eq!(meta(&r), "PDF \u{b7} 1 B", "types unknown: no hint");
        let entry = |id: &str, t: Vec<String>| ModelEntry {
            id: id.into(),
            input_types: Some(t),
            ..Default::default()
        };
        r.update(move |s, _| {
            s.models = vec![
                entry(&chosen, types(&["image/png"])),
                entry("reads-pdf", types(&["application/pdf"])),
            ];
        });
        frames(&mut r);
        assert_eq!(meta(&r), "PDF \u{b7} 1 B \u{b7} Opens with tools");
        r.update(|s, _| s.draft_model = Some("reads-pdf".into()));
        frames(&mut r);
        assert_eq!(meta(&r), "PDF \u{b7} 1 B", "follows the model");
    }

    #[test]
    fn dropping_on_the_chat_attaches_with_an_overlay_first() {
        let dir = Dir::new("drop");
        let path = dir.file("a.png");
        let mut r = rt();
        r.frame(0.0);
        // Over the transcript, then over the text field itself.
        for key in ["composer-toolbar", "composer"] {
            let rect = element(&r, key).expect(key);
            let at = Some((rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0));
            r.drag_files(vec![path.clone()], at);
            frames(&mut r);
            assert!(element(&r, "drop-overlay").is_some(), "{key}");
            r.drop_files(vec![path.clone()], at);
            frames(&mut r);
            assert!(element(&r, "drop-overlay").is_none(), "{key}");
            assert_eq!(names(&r.state), ["a.png"], "{key}");
            assert!(r.state.draft.text.is_empty(), "not typed as a path");
            r.update(|s, _| s.attach.files.clear());
            frames(&mut r);
        }
    }

    #[test]
    fn plus_opens_the_picker_and_attaches_what_it_returns() {
        let dir = Dir::new("pick");
        let mut r = rt();
        r.frame(0.0);
        let (x, y) = r.find("composer-attach").expect("plus button");
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        r.frame(1.0 / 60.0);
        r.resolve_file_dialog_files(Some(vec![dir.file("a.png"), dir.file("b.pdf")]))
            .expect("a dialog is open");
        frames(&mut r);
        assert_eq!(names(&r.state), ["a.png", "b.pdf"]);
        let (x, y) = r
            .find(&format!("attach/{}/remove", dir.0.join("a.png").display()))
            .expect("remove button");
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        frames(&mut r);
        assert_eq!(names(&r.state), ["b.pdf"]);
    }

    #[test]
    fn pasting_files_attaches_and_text_still_pastes() {
        let dir = Dir::new("paste");
        let mut s = demo_state();
        let mut tx = Tx::default();
        let files = ClipboardContent::new("").with_files([dir.file("a.png")]);
        assert!(paste(&mut s, &files, &mut tx));
        assert_eq!(names(&s), ["a.png"]);
        assert!(!paste(&mut s, &ClipboardContent::new("words"), &mut tx));
        assert_eq!(s.attach.files.len(), 1);
    }

    #[test]
    fn a_pasted_picture_is_saved_as_a_file() {
        let dir = Dir::new("picture");
        let path = save_pasted(&dir.0.join("in"), b"png").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"png");
        assert!(file_name(&path).starts_with("Pasted image "));
    }

    #[test]
    fn programs_are_shown_not_started() {
        for name in ["run.sh", "Thing.app", "a.command", "tool", "x.EXE"] {
            assert!(runs_when_opened(Path::new(name)), "{name}");
        }
        for name in ["a.png", "a.pdf", "notes.txt", "clip.mp4"] {
            assert!(!runs_when_opened(Path::new(name)), "{name}");
        }
    }

    #[test]
    fn labels_say_type_and_size() {
        assert_eq!(size_label(999), "999 B");
        assert_eq!(size_label(1_840_000), "1.8 MB");
        assert_eq!(size_label(999_900), "1.0 MB");
        assert_eq!(meta_label(&sample("a.png", 412_000)), "PNG \u{b7} 412 KB");
        assert_eq!(meta_label(&sample("Makefile", 10)), "10 B");
        for (name, want) in [
            ("a.mp4", Kind::Video),
            ("a.m4a", Kind::Audio),
            ("a.pdf", Kind::Pdf),
            ("a.webp", Kind::Image),
            ("a.docx", Kind::Text),
            ("a.zip", Kind::Other),
        ] {
            assert_eq!(kind(&sample(name, 1)), want, "{name}");
        }
    }
}
