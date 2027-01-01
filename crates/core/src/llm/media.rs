//! API-neutral media on user messages: what a file is, how big it counts, and (per wire API, in
//! its own submodule) how it is serialized. `ChatMessage.media` holds these; the attachments
//! module decides which files become one.

use std::sync::Arc;

/// One file handed to the model inline: base64 bytes shared by every clone of the message
/// (failover retries, recorded requests), never copied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Media {
    /// Normalised media type (`image/png`, `video/quicktime`, ...).
    pub mime: String,
    /// File name, for wire formats that carry one (PDF).
    pub name: String,
    pub data: Arc<String>,
}

impl Media {
    pub fn new(mime: impl Into<String>, name: impl Into<String>, data: Arc<String>) -> Self {
        Self {
            mime: normalize_mime(&mime.into()),
            name: name.into(),
            data,
        }
    }

    /// A compaction frame (always PNG).
    pub fn png(name: impl Into<String>, data: String) -> Self {
        Self {
            mime: "image/png".to_owned(),
            name: name.into(),
            data: Arc::new(data),
        }
    }

    pub fn kind(&self) -> Option<MediaKind> {
        MediaKind::of(&self.mime)
    }

    /// Decoded size in bytes, from the base64 length.
    pub fn bytes(&self) -> u64 {
        (self.data.len() as u64 / 4) * 3
    }
}

/// What a connection to a provider can carry inline, whatever the model accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MediaSupport {
    /// Images, video, audio and PDFs (the chat-completions API).
    #[default]
    Full,
    /// Images only (the agent CLIs are not known to take anything else).
    ImagesOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MediaKind {
    Image,
    Video,
    Audio,
    Pdf,
}

impl MediaKind {
    pub fn of(mime: &str) -> Option<Self> {
        let mime = normalize_mime(mime);
        match mime.split('/').next() {
            Some("image") => Some(Self::Image),
            Some("video") => Some(Self::Video),
            Some("audio") => Some(Self::Audio),
            _ if mime == "application/pdf" => Some(Self::Pdf),
            _ => None,
        }
    }

    /// Word used in the prompt note.
    pub fn label(self) -> &'static str {
        match self {
            Self::Image => "image",
            Self::Video => "video",
            Self::Audio => "audio",
            Self::Pdf => "PDF",
        }
    }

    /// Largest file sent inline, per kind. Bigger ones go by path only.
    pub fn inline_cap(self) -> u64 {
        match self {
            Self::Image => MAX_INLINE_IMAGE,
            Self::Video => MAX_INLINE_VIDEO,
            Self::Audio => MAX_INLINE_AUDIO,
            Self::Pdf => MAX_INLINE_PDF,
        }
    }
}

impl MediaKind {
    /// Short name stored in `MediaDropped.kinds`.
    pub fn slug(self) -> &'static str {
        match self {
            Self::Image => "image",
            Self::Video => "video",
            Self::Audio => "audio",
            Self::Pdf => "pdf",
        }
    }

    pub fn from_slug(s: &str) -> Option<Self> {
        [Self::Image, Self::Video, Self::Audio, Self::Pdf]
            .into_iter()
            .find(|k| k.slug() == s)
    }
}

/// Whether a provider error looks like a refusal of the media in the request (as opposed to an
/// outage or a bad key): a client error that names media, or a payload too large.
pub fn is_media_rejection(e: &super::LlmError) -> bool {
    let super::LlmError::Status { status, body } = e else {
        return false;
    };
    if *status == 413 {
        return true;
    }
    if !matches!(*status, 400 | 415 | 422) {
        return false;
    }
    let body = body.to_ascii_lowercase();
    [
        "video",
        "audio",
        "pdf",
        "file",
        "media",
        "modalit",
        "mime",
        "content type",
        "content-type",
        "content part",
        "portable",
        "too large",
        "payload",
    ]
    .iter()
    .any(|w| body.contains(w))
}

/// Largest image sent inline.
pub const MAX_INLINE_IMAGE: u64 = 5 * 1024 * 1024;
/// Largest video sent inline.
pub const MAX_INLINE_VIDEO: u64 = 20 * 1024 * 1024;
/// Largest audio file sent inline.
pub const MAX_INLINE_AUDIO: u64 = 10 * 1024 * 1024;
/// Largest PDF sent inline.
pub const MAX_INLINE_PDF: u64 = 10 * 1024 * 1024;
/// Most raw bytes of inline media in one request, across all messages.
pub const MAX_INLINE_TOTAL: u64 = 32 * 1024 * 1024;

/// Coarse billed-token estimates for inline media (providers differ widely; the provider's own
/// usage report replaces the estimate as soon as a step has run). They exist so base64 text is
/// never counted as text, which would overstate a 5 MB image by about a million tokens.
/// Images count like a compaction frame (`compact::FRAME_TOKENS`, passed in by the caller).
///
/// Observed on OpenCode Go: a 6 s 320x240 clip cost about 196 input tokens in total on
/// muse-ember-1.1 and 548 on mimo-v2.6-flash; a one-page text PDF about 2,560 on Ember; 3 s of
/// audio about 18 on MiMo. The rates below are deliberately on the generous side of those.
pub const VIDEO_TOKENS_PER_MB: u64 = 1_500;
pub const AUDIO_TOKENS_PER_MB: u64 = 250;
pub const PDF_TOKENS_PER_MB: u64 = 50_000;
/// No PDF is estimated below (a one-page PDF costs about 2,560) or above these.
pub const PDF_TOKENS_MIN: u64 = 2_500;
pub const PDF_TOKENS_MAX: u64 = 60_000;

/// Estimated tokens for `bytes` of one kind of media.
pub fn media_tokens(kind: MediaKind, bytes: u64, image_tokens: u64) -> u64 {
    let per_mb = |rate: u64| (bytes.saturating_mul(rate) / (1024 * 1024)).max(1);
    match kind {
        MediaKind::Image => image_tokens,
        MediaKind::Video => per_mb(VIDEO_TOKENS_PER_MB),
        MediaKind::Audio => per_mb(AUDIO_TOKENS_PER_MB),
        MediaKind::Pdf => per_mb(PDF_TOKENS_PER_MB).clamp(PDF_TOKENS_MIN, PDF_TOKENS_MAX),
    }
}

/// Lower-case a media type, drop parameters and fold the aliases providers list side by side
/// (`video/mov` and `video/quicktime`, `audio/mp3` and `audio/mpeg`) into one spelling.
pub fn normalize_mime(mime: &str) -> String {
    let m = mime
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    match m.as_str() {
        "image/jpg" | "image/pjpeg" => "image/jpeg",
        "video/mov" => "video/quicktime",
        "video/avi" | "video/msvideo" => "video/x-msvideo",
        "video/wmv" => "video/x-ms-wmv",
        "video/mpg" => "video/mpeg",
        "video/mkv" => "video/x-matroska",
        "video/flv" => "video/x-flv",
        "video/3gp" => "video/3gpp",
        "audio/mp3" | "audio/x-mp3" | "audio/mpeg3" => "audio/mpeg",
        "audio/m4a" | "audio/x-m4a" => "audio/mp4",
        "audio/x-wav" | "audio/wave" | "audio/vnd.wave" => "audio/wav",
        "audio/x-flac" => "audio/flac",
        "audio/x-aiff" | "audio/aif" => "audio/aiff",
        "application/x-pdf" => "application/pdf",
        _ => return m,
    }
    .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aliases_fold_to_one_spelling() {
        for (a, b) in [
            ("video/mov", "video/quicktime"),
            ("Video/QuickTime", "video/quicktime"),
            ("video/avi", "video/x-msvideo"),
            ("audio/mp3", "audio/mpeg"),
            ("audio/m4a", "audio/mp4"),
            ("image/jpg", "image/jpeg"),
            ("audio/wav; codecs=1", "audio/wav"),
            ("application/pdf", "application/pdf"),
        ] {
            assert_eq!(normalize_mime(a), b, "{a}");
        }
    }

    #[test]
    fn recognises_media_refusals_only() {
        use crate::llm::LlmError::{Api, Status};
        let st = |status, body: &str| Status {
            status,
            body: body.to_owned(),
        };
        assert!(is_media_rejection(&st(
            400,
            "Unsupported content type: video/mp4"
        )));
        assert!(is_media_rejection(&st(422, "invalid file_data")));
        assert!(is_media_rejection(&st(413, "")));
        // Live, from OpenCode Go: a model that is native to another API, asked for video over
        // chat-completions.
        assert!(is_media_rejection(&st(
            400,
            r#"{"error":{"type":"invalid_request_error","message":"messages[0].content[1].type: content type video_url is not portable"}}"#
        )));
        assert!(!is_media_rejection(&st(400, "bad tool schema")));
        assert!(!is_media_rejection(&st(429, "video quota")));
        assert!(!is_media_rejection(&st(500, "video")));
        assert!(!is_media_rejection(&Api("video".into())));
        assert_eq!(MediaKind::from_slug("pdf"), Some(MediaKind::Pdf));
        assert_eq!(MediaKind::from_slug("x"), None);
    }

    #[test]
    fn kinds_and_estimates() {
        assert_eq!(MediaKind::of("image/png"), Some(MediaKind::Image));
        assert_eq!(MediaKind::of("video/mov"), Some(MediaKind::Video));
        assert_eq!(MediaKind::of("audio/mp3"), Some(MediaKind::Audio));
        assert_eq!(MediaKind::of("application/pdf"), Some(MediaKind::Pdf));
        assert_eq!(MediaKind::of("text/plain"), None);
        assert_eq!(media_tokens(MediaKind::Image, 5_000_000, 3_300), 3_300);
        assert_eq!(
            media_tokens(MediaKind::Video, 2 * 1024 * 1024, 3_300),
            3_000
        );
        assert_eq!(
            media_tokens(MediaKind::Pdf, 1024 * 1024 * 10, 3_300),
            60_000
        );
        // A one-page PDF is about 2,560 tokens in practice; a tiny clip or sound is small.
        assert_eq!(media_tokens(MediaKind::Pdf, 2_000, 3_300), 2_500);
        assert!(media_tokens(MediaKind::Video, 100 * 1024, 3_300) < 400);
        assert!(media_tokens(MediaKind::Audio, 96 * 1024, 3_300) < 100);
        // Never a million tokens for a base64 string: the estimate ignores text length.
        let m = Media::new("image/png", "a.png", Arc::new("A".repeat(4_000_000)));
        assert_eq!(m.bytes(), 3_000_000);
    }
}
