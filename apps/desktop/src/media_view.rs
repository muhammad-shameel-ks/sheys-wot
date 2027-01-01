//! The Media tab: every picture, clip and document of the conversation.

use super::attachments::{self, Attachment};
use super::side_panel::{self, PAD, Tab};
use super::*;

const GAP: f32 = 12.0;
const MIN_TILE: f32 = 128.0;

pub(crate) fn load(s: &mut State) -> bool {
    let Some(id) = side_panel::session(s) else {
        return false;
    };
    if s.demo {
        return side_panel::seed(&mut s.side.media, id, || {
            vec![
                attachments::sample_picture(),
                attachments::sample("walkthrough.mp4", 18_400_000),
                attachments::sample("Launch brief.pdf", 1_840_000),
                attachments::sample("interview.mp3", 6_200_000),
                attachments::sample("numbers.csv", 9_300),
            ]
        });
    }
    let op = serde_json::json!({ "type": "list_media", "session": id });
    let rev = s.side.turns;
    side_panel::load(s, |side| &mut side.media, id, rev, op)
}

/// Show picture `i` of `list` in the app's viewer, between its viewable neighbours; anything
/// the viewer cannot decode opens with the system's as before.
fn open_image(s: &mut State, tx: &mut Tx, list: &[Attachment], i: usize) {
    let Some(a) = list.get(i) else { return };
    if !lightbox::viewable(&a.path) {
        attachments::open(s, tx, &a.path);
        return;
    }
    let images: Vec<std::path::PathBuf> = list
        .iter()
        .filter(|x| matches!(attachments::kind(x), attachments::Kind::Image))
        .map(|x| x.path.clone())
        .filter(|p| lightbox::viewable(p))
        .collect();
    let at = images.iter().position(|p| *p == a.path).unwrap_or(0);
    lightbox::open(s, images, at);
}

fn open(s: &mut State, tx: &mut Tx, i: usize) {
    let list = s.side.media.data.clone().unwrap_or_default();
    match list.get(i) {
        Some(a) if matches!(attachments::kind(a), attachments::Kind::Image) => {
            open_image(s, tx, &list, i)
        }
        Some(a) => attachments::open(s, tx, &a.path),
        None => {}
    }
}

pub(crate) fn view(s: &State, w: f32) -> El {
    let nothing = "No media yet";
    if side_panel::session(s).is_none() {
        return side_panel::no_chat("media", icons::Icon::Image, nothing);
    }
    let media = match side_panel::ready(&s.side.media, Tab::Media) {
        Ok(media) => media,
        Err(stand_in) => return stand_in,
    };
    if media.is_empty() {
        return side_panel::empty(
            "side-media-empty",
            icons::Icon::Image,
            nothing,
            "Pictures and files you attach or the wot makes show up here.",
        );
    }
    let w = w - 2.0 * PAD - 2.0;
    let columns = (((w + GAP) / (MIN_TILE + GAP)) as usize).max(2);
    let side = ((w + GAP) / columns as f32 - GAP).floor();
    let list = col()
        .key("media-list")
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows(
            media.len().div_ceil(columns),
            side + 44.0 * theme::text_scale() + GAP,
            |_: &State, i| std::borrow::Cow::Owned(format!("media-row/{i}")),
            move |s: &State, r| {
                let media = s.side.media.data.as_deref().unwrap_or_default();
                let mut line = row().w_full().gap(GAP).pb(GAP);
                for (i, a) in media.iter().enumerate().skip(r * columns).take(columns) {
                    line = line.child(tile(s, a, i, side));
                }
                line
            },
        )
        .virtual_rows_version((
            s.side.media.version,
            columns,
            side.to_bits(),
            s.appearance_gen,
        ));
    side_panel::scroller("side-media-scroll")
        .px(PAD)
        .py(PAD)
        .child(list)
}

fn tile(s: &State, a: &Attachment, i: usize, side: f32) -> El {
    col()
        .key(format!("media/{i}"))
        .role("button")
        .label(format!("Open {}", a.name))
        .w(side)
        .shrink_by(0.0)
        .gap(2.0)
        .radius(12.0)
        .press_scale(0.98)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .focus_ring(1.5, 2.0, c(TEXT))
        .on_press(move |st: &mut State, tx: &mut Tx| open(st, tx, i))
        .child(
            attachments::preview(s, a, &format!("media-{i}"), side, 12.0)
                .border(1.0, c(BORDER2))
                .mb(6.0),
        )
        .child(
            text(a.name.clone())
                .font(body(13.0, 500.0))
                .color(c(TEXT))
                .w_full()
                .truncate(),
        )
        .child(
            text(attachments::meta_label(a))
                .font(body(12.0, 400.0))
                .color(c(TEXT3))
                .w_full()
                .truncate(),
        )
}
