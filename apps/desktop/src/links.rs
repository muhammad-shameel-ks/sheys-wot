//! Links in chat: resting on one shows where it goes, with a button for a QR code that opens the
//! same page on a phone.
use crate::*;
use rune::Side;
use std::sync::Arc;
use std::time::Duration;

pub(crate) const TIP_AFTER: Duration = Duration::from_millis(250);
/// Long enough to move from the link onto the tip.
pub(crate) const TIP_LINGER: Duration = Duration::from_millis(300);

#[derive(Default)]
pub(crate) struct LinksState {
    tip: Option<Tip>,
    /// The link whose QR code is open.
    pub qr: Option<Arc<str>>,
}

struct Tip {
    url: Arc<str>,
    /// The piece of link text the tip sits on.
    anchor: String,
    /// The pane that text is in (`None`: the main one).
    pane: Option<pane::PaneId>,
    /// What the pointer is on now: a piece of the link, or the tip itself.
    on: String,
}

const TIP_KEY: &str = "link-tip";

/// The pointer came to rest on a piece of a link, or left it for a moment.
pub(crate) fn hover(s: &mut State, url: &Arc<str>, key: &str, inside: bool) {
    match &mut s.links.tip {
        // Along the words of one link the tip stays where it is.
        Some(tip) if inside && tip.url == *url && (key == TIP_KEY || tip.pane == pane::here()) => {
            tip.on = key.to_string()
        }
        _ if inside => {
            s.links.tip = Some(Tip {
                url: url.clone(),
                anchor: key.to_string(),
                pane: pane::here(),
                on: key.to_string(),
            });
        }
        Some(tip) if tip.on == key => s.links.tip = None,
        _ => {}
    }
}

pub(crate) fn open(s: &mut State, tx: &mut Tx, url: &str) {
    s.links.tip = None;
    if tx.open_url(url).is_err() {
        set_error_note(s, "That link can't be opened.");
    }
}

fn show_qr(s: &mut State, url: &Arc<str>) {
    s.links.tip = None;
    s.links.qr = Some(url.clone());
}

fn close_qr(s: &mut State) {
    s.links.qr = None;
}

pub(crate) fn tip_view(s: &State) -> Option<El> {
    let tip = s.links.tip.as_ref()?;
    let (hovered, shown) = (tip.url.clone(), tip.url.clone());
    let mut card = row()
        .key(TIP_KEY)
        .anchored(tip.anchor.clone(), Side::Top, Align::Start, 6.0);
    if let Some(id) = tip.pane {
        card = card.anchored_scope(pane::root_key(id));
    }
    Some(
        card.max_w(420.0)
            .h(36.0)
            .pl(12.0)
            .pr(4.0)
            .gap(8.0)
            .center_y()
            .radius(R_CARD)
            .fill(c(SURFACE2))
            .border(1.0, c(BORDER3))
            .shadow(4.0, 16.0, c("#00000066"))
            .transition(enter_snap())
            .enter_in_instant()
            .hover_delays(Duration::ZERO, TIP_LINGER)
            .on_hover_change(move |st: &mut State, inside, _tx: &mut Tx| {
                hover(st, &hovered, TIP_KEY, inside);
            })
            .child(
                text(tip.url.to_string())
                    .key("link-tip-url")
                    .font(body(13.0, 400.0))
                    .color(c(TEXT2))
                    .shrink()
                    .min_w(0.0)
                    .truncate(),
            )
            .child(
                el().key("link-tip-qr")
                    .role("button")
                    .label("Show QR code")
                    .help("Show QR code")
                    .size(28.0, 28.0)
                    .center()
                    .radius(R_CHIP)
                    .hover_fill(c(BUBBLE_BOT))
                    .press_scale(0.97)
                    .on_press(move |st: &mut State| show_qr(st, &shown))
                    .child(icons::icon(
                        "link-tip-qr-icon",
                        icons::Icon::QrCode,
                        16.0,
                        c(TEXT),
                    )),
            ),
    )
}

pub(crate) fn qr_modal(url: &str) -> El {
    let code = qr::view("link-qr-code", url, 300.0).unwrap_or_else(|| {
        text("This link is too long for a QR code.")
            .font(body(13.5, 400.0))
            .color(c(TEXT2))
    });
    col()
        .key("link-qr")
        .w(360.0)
        .radius(R_MODAL)
        .fill(c("#171717"))
        .border(1.0, c(BORDER2))
        .px(22.0)
        .py(20.0)
        .gap(14.0)
        .items_center()
        .shadow(12.0, 40.0, c("#00000088"))
        .transition(enter_card())
        .enter_in_instant()
        .modal(true, close_qr)
        .child(
            text("Scan to open on your phone")
                .font(body(15.0, 600.0))
                .color(c(TEXT)),
        )
        .child(code)
        .child(
            text(url.to_string())
                .key("link-qr-url")
                .font(body(13.0, 400.0))
                .color(c(TEXT2))
                .max_w(316.0)
                .wrap_anywhere(),
        )
        .child(pill_button(
            "link-qr-close".into(),
            "Close".into(),
            false,
            close_qr,
        ))
}
