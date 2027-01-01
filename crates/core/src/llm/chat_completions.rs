//! Media parts of an OpenAI-compatible chat-completions request. One module per wire API, so a
//! Responses or Messages serializer can sit beside this one and reuse [`super::media::Media`].
//!
//! Shapes (OpenCode's own chat-completions lowering, `packages/ai/src/protocols/openai-chat.ts`):
//!
//! | kind  | part |
//! |-------|------|
//! | image | `{"type":"image_url","image_url":{"url":"data:<mime>;base64,<b64>"}}` |
//! | video | `{"type":"video_url","video_url":{"url":"data:<mime>;base64,<b64>"}}` |
//! | audio | `{"type":"input_audio","input_audio":{"data":"<raw b64>","format":"mp3"}}` |
//! | PDF   | `{"type":"file","file":{"filename":"a.pdf","file_data":"data:application/pdf;base64,<b64>"}}` |
//!
//! Live check: Xiaomi MiMo accepts this audio shape too (it also takes a data URL), so every
//! model gets the standard one. [`Style`] stays as the seam for a model that needs otherwise.

use serde::Serialize;
use serde::ser::{SerializeMap, SerializeSeq, Serializer};

use super::ChatMessage;
use super::media::{Media, MediaKind};

/// Per-model spelling differences inside the chat-completions API.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Style {
    /// `input_audio.data` is a `data:` URL and there is no `format`. No model needs it today.
    pub audio_data_url: bool,
}

impl Style {
    pub fn for_model(_model: &str) -> Self {
        Self::default()
    }
}

/// The `messages` array, serialized with a model's style.
pub struct Messages<'a> {
    pub messages: &'a [ChatMessage],
    pub style: Style,
}

impl Serialize for Messages<'_> {
    fn serialize<S: Serializer>(&self, ser: S) -> Result<S::Ok, S::Error> {
        let mut seq = ser.serialize_seq(Some(self.messages.len()))?;
        for m in self.messages {
            seq.serialize_element(&Styled(m, self.style))?;
        }
        seq.end()
    }
}

struct Styled<'a>(&'a ChatMessage, Style);

impl Serialize for Styled<'_> {
    fn serialize<S: Serializer>(&self, ser: S) -> Result<S::Ok, S::Error> {
        serialize_message(self.0, self.1, ser)
    }
}

pub(super) fn serialize_message<S: Serializer>(
    msg: &ChatMessage,
    style: Style,
    ser: S,
) -> Result<S::Ok, S::Error> {
    let mut m = ser.serialize_map(None)?;
    m.serialize_entry("role", msg.role)?;
    if msg.media.is_empty() {
        if let Some(c) = &msg.content {
            m.serialize_entry("content", c)?;
        }
    } else {
        m.serialize_entry(
            "content",
            &ContentParts {
                text: msg.content.as_deref().unwrap_or(""),
                media: &msg.media,
                style,
            },
        )?;
    }
    if let Some(t) = &msg.tool_calls {
        m.serialize_entry("tool_calls", t)?;
    }
    if let Some(t) = &msg.tool_call_id {
        m.serialize_entry("tool_call_id", t)?;
    }
    m.end()
}

/// `content` as a list of parts: the text, then each media item, serialized straight from the
/// shared base64 (no intermediate `Value` or `String` copy of the payload).
struct ContentParts<'a> {
    text: &'a str,
    media: &'a [Media],
    style: Style,
}

impl Serialize for ContentParts<'_> {
    fn serialize<S: Serializer>(&self, ser: S) -> Result<S::Ok, S::Error> {
        let mut seq = ser.serialize_seq(Some(self.media.len() + 1))?;
        seq.serialize_element(&serde_json::json!({"type": "text", "text": self.text}))?;
        for m in self.media {
            seq.serialize_element(&Part(m, self.style))?;
        }
        seq.end()
    }
}

/// `data:<mime>;base64,<payload>`, written without building the string.
struct DataUrl<'a>(&'a Media);

impl Serialize for DataUrl<'_> {
    fn serialize<S: Serializer>(&self, ser: S) -> Result<S::Ok, S::Error> {
        ser.collect_str(&format_args!("data:{};base64,{}", self.0.mime, self.0.data))
    }
}

/// `{"url": <data url>}`, the body of `image_url` and `video_url`.
struct UrlObject<'a>(&'a Media);

impl Serialize for UrlObject<'_> {
    fn serialize<S: Serializer>(&self, ser: S) -> Result<S::Ok, S::Error> {
        let mut m = ser.serialize_map(Some(1))?;
        m.serialize_entry("url", &DataUrl(self.0))?;
        m.end()
    }
}

/// `input_audio` body in OpenAI's spelling: raw base64 plus a format name.
struct AudioBody<'a>(&'a Media, Style);

impl Serialize for AudioBody<'_> {
    fn serialize<S: Serializer>(&self, ser: S) -> Result<S::Ok, S::Error> {
        if self.1.audio_data_url {
            let mut m = ser.serialize_map(Some(1))?;
            m.serialize_entry("data", &DataUrl(self.0))?;
            return m.end();
        }
        let mut m = ser.serialize_map(Some(2))?;
        m.serialize_entry("data", self.0.data.as_str())?;
        m.serialize_entry("format", audio_format(&self.0.mime))?;
        m.end()
    }
}

/// OpenAI names audio by format, not media type: `audio/mpeg` is `mp3`, `x-` prefixes go.
pub fn audio_format(mime: &str) -> &str {
    let sub = mime.rsplit('/').next().unwrap_or(mime);
    let sub = sub.strip_prefix("x-").unwrap_or(sub);
    match sub {
        "mpeg" => "mp3",
        other => other,
    }
}

struct FileBody<'a>(&'a Media);

impl Serialize for FileBody<'_> {
    fn serialize<S: Serializer>(&self, ser: S) -> Result<S::Ok, S::Error> {
        let mut m = ser.serialize_map(Some(2))?;
        let name = if self.0.name.is_empty() {
            "document.pdf"
        } else {
            self.0.name.as_str()
        };
        m.serialize_entry("filename", name)?;
        m.serialize_entry("file_data", &DataUrl(self.0))?;
        m.end()
    }
}

struct Part<'a>(&'a Media, Style);

impl Serialize for Part<'_> {
    fn serialize<S: Serializer>(&self, ser: S) -> Result<S::Ok, S::Error> {
        let media = self.0;
        let mut m = ser.serialize_map(Some(2))?;
        match media.kind() {
            // Compaction frames and anything unclassified are images.
            Some(MediaKind::Image) | None => {
                m.serialize_entry("type", "image_url")?;
                m.serialize_entry("image_url", &UrlObject(media))?;
            }
            Some(MediaKind::Video) => {
                m.serialize_entry("type", "video_url")?;
                m.serialize_entry("video_url", &UrlObject(media))?;
            }
            Some(MediaKind::Audio) => {
                m.serialize_entry("type", "input_audio")?;
                m.serialize_entry("input_audio", &AudioBody(media, self.1))?;
            }
            Some(MediaKind::Pdf) => {
                m.serialize_entry("type", "file")?;
                m.serialize_entry("file", &FileBody(media))?;
            }
        }
        m.end()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serde_json::json;

    use super::*;

    fn msg(items: &[(&str, &str)]) -> ChatMessage {
        let media = items
            .iter()
            .map(|(mime, name)| Media::new(*mime, *name, Arc::new("QUJD".to_owned())))
            .collect();
        ChatMessage::user_with_media("look", Arc::new(media))
    }

    fn wire(m: &ChatMessage, style: Style) -> serde_json::Value {
        serde_json::to_value(Messages {
            messages: std::slice::from_ref(m),
            style,
        })
        .unwrap()[0]["content"]
            .clone()
    }

    #[test]
    fn every_kind_has_its_documented_part() {
        let m = msg(&[
            ("image/png", "a.png"),
            ("video/mov", "c.mov"),
            ("audio/mpeg", "s.mp3"),
            ("application/pdf", "doc.pdf"),
        ]);
        assert_eq!(
            wire(&m, Style::default()),
            json!([
                {"type": "text", "text": "look"},
                {"type": "image_url", "image_url": {"url": "data:image/png;base64,QUJD"}},
                {"type": "video_url", "video_url": {"url": "data:video/quicktime;base64,QUJD"}},
                {"type": "input_audio", "input_audio": {"data": "QUJD", "format": "mp3"}},
                {"type": "file", "file": {"filename": "doc.pdf", "file_data": "data:application/pdf;base64,QUJD"}},
            ])
        );
    }

    #[test]
    fn every_model_gets_raw_base64_audio_with_a_format_and_the_data_url_style_is_opt_in() {
        assert!(!Style::for_model("mimo-v2.6-flash").audio_data_url);
        let m = msg(&[("audio/wav", "s.wav")]);
        assert_eq!(
            wire(&m, Style::for_model("mimo-v2.6-flash"))[1],
            json!({"type": "input_audio", "input_audio": {"data": "QUJD", "format": "wav"}})
        );
        assert_eq!(
            wire(
                &m,
                Style {
                    audio_data_url: true
                }
            )[1],
            json!({"type": "input_audio", "input_audio": {"data": "data:audio/wav;base64,QUJD"}})
        );
    }

    #[test]
    fn audio_formats_and_default_pdf_name() {
        assert_eq!(audio_format("audio/mpeg"), "mp3");
        assert_eq!(audio_format("audio/x-flac"), "flac");
        assert_eq!(audio_format("audio/wav"), "wav");
        let m = msg(&[("application/pdf", "")]);
        assert_eq!(
            wire(&m, Style::default())[1]["file"]["filename"],
            "document.pdf"
        );
    }

    #[test]
    fn plain_messages_and_the_default_impl_agree() {
        let m = msg(&[("image/png", "a.png")]);
        assert_eq!(
            serde_json::to_value(&m).unwrap()["content"],
            wire(&m, Style::default())
        );
        let plain = ChatMessage::user("hi");
        assert_eq!(serde_json::to_value(&plain).unwrap()["content"], "hi");
    }
}
