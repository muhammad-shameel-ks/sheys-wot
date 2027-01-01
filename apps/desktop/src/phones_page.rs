//! Phones: remote access through the user's own tunnel, pairing and paired phones, plus the QR card
//! a wot shows in chat. The pairing link is a secret: it is fetched here, straight from the daemon,
//! and is in no event, log or message a wot could read.
use crate::*;
use rune::tok::motion;

const DEFAULT_PORT: u64 = 6769;
/// How often the open page looks again (a phone connected, or was paired).
const REFRESH_EVERY: f64 = 3.0;

#[derive(Clone, Debug, Default, PartialEq)]
struct Phone {
    id: String,
    name: String,
    connected: bool,
    last_seen_ms: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Info {
    enabled: bool,
    listening: bool,
    url: String,
    port: u64,
    phones: Vec<Phone>,
}

struct Link {
    url: String,
    expires_at_ms: i64,
}

pub(crate) struct PhonesState {
    info: Option<Info>,
    /// The current pairing code. There is only ever one, so chat and Settings show the same.
    link: Option<Link>,
    /// The chat pairing whose link was asked for, and why that failed.
    asked: Option<String>,
    asked_error: String,
    url: TextEdit,
    port: TextEdit,
    checking: bool,
    status: String,
    status_error: bool,
    /// The phone whose Unpair button was pressed once.
    armed: String,
    last_refresh_t: f64,
}

impl Default for PhonesState {
    fn default() -> Self {
        Self {
            info: None,
            link: None,
            asked: None,
            asked_error: String::new(),
            url: TextEdit::new(""),
            port: TextEdit::new(""),
            checking: false,
            status: String::new(),
            status_error: false,
            armed: String::new(),
            last_refresh_t: 0.0,
        }
    }
}

// ---------------------------------------------------------------- daemon

/// Send an op whose failure is ours to show (`kind` starts with `phones_`).
fn ask(s: &mut State, kind: &str, op: serde_json::Value) {
    let req = s.next_req();
    if send_op_with_id(s, req.clone(), op) {
        s.pending.insert(req, (kind.to_string(), String::new()));
    } else {
        failed(s, kind, "The daemon is not connected.".into());
    }
}

fn say(s: &mut State, text: impl Into<String>, error: bool) {
    s.phones.status = text.into();
    s.phones.status_error = error;
}

pub(crate) fn failed(s: &mut State, kind: &str, why: String) {
    if kind == "phones_chat_link" {
        s.phones.asked_error = why;
        return;
    }
    s.phones.checking = false;
    say(s, why, true);
}

fn refresh(s: &mut State) {
    if s.connected {
        ask(s, "phones_get", serde_json::json!({ "type": "get_remote" }));
    }
}

pub(crate) fn on_open(s: &mut State) {
    s.phones.armed.clear();
    say(s, "", false);
    s.phones.info = None;
    if s.connected {
        refresh(s);
    } else {
        set_info(s, demo_info());
    }
}

/// Per poll: keep the open page fresh, fetch the link for a pairing in the chat on screen, and
/// drop a code that ran out.
pub(crate) fn tick(s: &mut State, t: f64) -> bool {
    let expired = s.phones.link.take_if(|l| l.expires_at_ms <= now_ms());
    if s.connected
        && t - s.phones.last_refresh_t >= REFRESH_EVERY
        && settings_page::on_page(s, settings_page::RailDest::Phones)
    {
        s.phones.last_refresh_t = t;
        refresh(s);
    }
    let open = s
        .cur()
        .and_then(|x| x.pairing.as_ref())
        .map(|p| p.0.clone());
    if s.connected
        && let Some(id) = open
        && s.phones.asked.as_ref() != Some(&id)
    {
        s.phones.asked = Some(id.clone());
        s.phones.asked_error.clear();
        s.phones.link = None;
        ask(
            s,
            "phones_chat_link",
            serde_json::json!({ "type": "pair_device", "request": id }),
        );
        return true;
    }
    expired.is_some()
}

fn info_of(v: &serde_json::Value) -> Info {
    Info {
        enabled: get(v, "enabled").as_bool().unwrap_or(false),
        listening: get(v, "listening").as_bool().unwrap_or(false),
        url: get_str(v, "url"),
        port: get(v, "port").as_u64().unwrap_or(DEFAULT_PORT),
        phones: get(v, "devices")
            .as_array()
            .into_iter()
            .flatten()
            .map(|d| Phone {
                id: get_str(d, "id"),
                name: get_str(d, "name"),
                connected: get(d, "connected").as_bool().unwrap_or(false),
                last_seen_ms: get(d, "last_seen_ms").as_i64(),
            })
            .collect(),
    }
}

fn set_info(s: &mut State, info: Info) -> bool {
    if s.phones.info.as_ref() == Some(&info) {
        return false;
    }
    let before = s.phones.info.replace(info.clone());
    let changed_address = before
        .as_ref()
        .is_none_or(|b| (&b.url, b.port) != (&info.url, info.port));
    if changed_address {
        s.phones.url = TextEdit::new(info.url.clone());
        s.phones.port = TextEdit::new(info.port.to_string());
    }
    if !info.enabled {
        s.phones.link = None;
    }
    if let Some(before) = before {
        let new = info
            .phones
            .iter()
            .find(|p| before.phones.iter().all(|b| b.id != p.id));
        if let Some(phone) = new {
            // The code was used up.
            s.phones.link = None;
            say(s, format!("Paired with {}.", phone.name), false);
        }
    }
    true
}

pub(crate) fn handle(s: &mut State, msg: &serde_json::Value) -> bool {
    s.pending.remove(&get_str(msg, "req_id"));
    match get_str(msg, "type").as_str() {
        "remote" => set_info(s, info_of(get(msg, "remote"))),
        "remote_check" => {
            s.phones.checking = false;
            let ok = get(msg, "ok").as_bool().unwrap_or(false);
            say(s, get_str(msg, "message"), !ok);
            true
        }
        "pairing" => {
            s.phones.link = Some(Link {
                url: get_str(msg, "link"),
                expires_at_ms: get(msg, "expires_at_ms").as_i64().unwrap_or(0),
            });
            true
        }
        _ => false,
    }
}

/// `{id, expires_at_ms}` of an open pairing in a chat.
pub(crate) fn request_of(v: &serde_json::Value) -> Option<(String, i64)> {
    let expires = get(v, "expires_at_ms").as_i64()?;
    (expires > now_ms()).then(|| (get_str(v, "id"), expires))
}

/// The line left in the chat, worded like the daemon's own snapshot notice.
pub(crate) fn outcome(outcome: &str, phone: &str) -> String {
    if phone.is_empty() {
        format!("Phone pairing {outcome}")
    } else {
        format!("Paired with {phone}")
    }
}

// ---------------------------------------------------------------- actions

fn save(s: &mut State) {
    let url = s.phones.url.text.trim().to_string();
    if url.is_empty() {
        return say(s, "Enter the address of your tunnel first.", true);
    }
    let Some(port) = s
        .phones
        .port
        .text
        .trim()
        .parse::<u16>()
        .ok()
        .filter(|p| *p > 0)
    else {
        return say(s, "The port must be a number from 1 to 65535.", true);
    };
    say(s, "", false);
    ask(
        s,
        "phones_set",
        serde_json::json!({ "type": "set_remote", "enabled": true, "url": url, "port": port }),
    );
}

fn turn_off(s: &mut State) {
    say(s, "", false);
    ask(
        s,
        "phones_set",
        serde_json::json!({ "type": "set_remote", "enabled": false }),
    );
}

fn check(s: &mut State) {
    s.phones.checking = true;
    say(s, "Checking\u{2026}", false);
    ask(
        s,
        "phones_check",
        serde_json::json!({ "type": "check_remote" }),
    );
}

fn pair(s: &mut State) {
    say(s, "", false);
    ask(
        s,
        "phones_pair",
        serde_json::json!({ "type": "pair_device" }),
    );
}

fn unpair(s: &mut State, id: &str) {
    if s.phones.armed != id {
        s.phones.armed = id.to_string();
        return;
    }
    s.phones.armed.clear();
    ask(
        s,
        "phones_revoke",
        serde_json::json!({ "type": "revoke_device", "id": id }),
    );
}

/// A new chat with the default wot, the request typed but not sent.
fn ask_wot(s: &mut State) {
    settings_page::close(s);
    new_chat(s);
    s.draft_bot = s.default_bot();
    s.draft = TextEdit::new("Help me connect my phone");
}

// ---------------------------------------------------------------- views

fn note(key: &str, words: &str) -> El {
    text(words.to_string())
        .key(key.to_string())
        .font(body(13.0, 400.0))
        .color(c(TEXT3))
        .w_full()
        .shrink()
        .min_w(0.0)
        .wrap()
}

/// The QR code of the current link, or why there is none yet.
fn code(s: &State, key: &str) -> El {
    match &s.phones.link {
        Some(l) => qr::view(key, &l.url, 280.0)
            .unwrap_or_else(|| note(key, "The address is too long for a QR code.")),
        None if s.phones.asked_error.is_empty() => note(key, "Getting a code\u{2026}"),
        None => note(key, &s.phones.asked_error),
    }
}

const CODE_NOTE: &str = "Scan it with the wot app. It works once, for 10 minutes. Anyone who scans \
                         it can use your wots, so don't share it.";

/// A short centred line under a code in the chat.
fn caption(key: &str, words: String) -> El {
    text(words)
        .key(key.to_string())
        .font(body(13.0, 400.0))
        .color(c(TEXT3))
        .max_w(480.0)
        .wrap()
}

/// In the chat of the wot that started a pairing: the code itself, no card around it.
pub(crate) fn pairing_card(s: &State, id: &str, expires_at_ms: i64) -> El {
    let card = col()
        .key(format!("pairing/{id}"))
        .w_full()
        .py(8.0)
        .gap(12.0)
        .items_center()
        .transition(enter_card())
        .enter_in_instant();
    // The daemon's own "expired" notice follows; until then don't offer a dead code.
    if expires_at_ms <= now_ms() {
        return card.child(caption(
            "pairing-note",
            "This code has expired. Ask for a new one.".into(),
        ));
    }
    let until = rune::LocalTime::at(expires_at_ms);
    card.child(code(s, "pairing-code")).child(caption(
        "pairing-note",
        format!(
            "Scan with the wot app. Works once, until {:02}:{:02}. Don\u{2019}t share it.",
            until.hour, until.minute
        ),
    ))
}

fn field(
    value: &TextEdit,
    key: &str,
    label: &'static str,
    placeholder: &'static str,
    on_edit: impl Fn(&mut State) -> &mut TextEdit + 'static,
) -> El {
    col()
        .key(format!("{key}-field"))
        .gap(6.0)
        .min_w(0.0)
        .child(text(label).font(body(13.0, 500.0)).color(c(TEXT2)))
        .child(
            text_input(value, body(13.5, 400.0))
                .key(key.to_string())
                .label(label)
                .placeholder(placeholder, c(TEXT3))
                .color(c(TEXT))
                .align_y(Align::Center)
                .w_full()
                .h(36.0)
                .px(12.0)
                .radius(R_CONTROL)
                .fill(c("#101010"))
                .border(1.0, c(BORDER3))
                .motion(motion::SNAP)
                .on_edit(on_edit),
        )
}

fn card(key: &str) -> El {
    col()
        .key(key.to_string())
        .w_full()
        .radius(R_CARD)
        .fill(c(SURFACE))
        .border(1.0, c(BORDER))
        .px(16.0)
        .py(14.0)
        .gap(12.0)
}

fn access(s: &State, info: &Info) -> El {
    let p = &s.phones;
    let edited = p.url.text.trim() != info.url || p.port.text.trim() != info.port.to_string();
    let mut actions = row().key("phones-actions").gap(8.0).flex_wrap();
    if !info.enabled || edited || !info.listening {
        let label = if info.enabled { "Save" } else { "Turn on" };
        actions = actions.child(pill_button("phones-save".into(), label.into(), true, save));
    }
    if info.enabled {
        if info.listening && !p.checking {
            actions = actions.child(pill_button(
                "phones-check".into(),
                "Check connection".into(),
                false,
                check,
            ));
        }
        actions = actions.child(pill_button(
            "phones-off".into(),
            "Turn off".into(),
            false,
            turn_off,
        ));
    } else {
        actions = actions.child(pill_button(
            "phones-ask-wot".into(),
            format!("Set it up with {}", s.bot_tag(&s.default_bot())),
            false,
            ask_wot,
        ));
    }
    let state = match (info.enabled, info.listening) {
        (false, _) => "Off. Your wots can only be reached from this computer.".to_string(),
        (true, true) => format!(
            "On. Your tunnel must forward this address to http://localhost:{}. Never forward the \
             web UI's port: it has no login.",
            info.port
        ),
        (true, false) => format!(
            "Port {} could not be opened. Something else may be using it; try another.",
            info.port
        ),
    };
    card("phones-access")
        .child(note("phones-state", &state))
        .child(
            row()
                .key("phones-fields")
                .w_full()
                .gap(10.0)
                .child(
                    field(
                        &p.url,
                        "phones-url",
                        "Address",
                        "wot.example.com",
                        |st: &mut State| &mut st.phones.url,
                    )
                    .grow(1.0)
                    .shrink(),
                )
                .child(
                    field(&p.port, "phones-port", "Port", "6769", |st: &mut State| {
                        &mut st.phones.port
                    })
                    .w(96.0),
                ),
        )
        .child(actions)
}

fn phone_row(s: &State, phone: &Phone) -> El {
    let (seen, colour) = if phone.connected {
        ("Connected".to_string(), GREEN_OK)
    } else {
        let ago = phone.last_seen_ms.and_then(|ms| rel_time(ms, now_ms()));
        let seen = ago.map_or("Never connected".into(), |a| {
            format!("Last seen {}", a.to_lowercase())
        });
        (seen, TEXT3)
    };
    let armed = s.phones.armed == phone.id;
    let id = phone.id.clone();
    row()
        .key(format!("phone/{}", phone.id))
        .w_full()
        .min_h(48.0)
        .gap(12.0)
        .center_y()
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(phone.name.clone())
                        .font(body(13.5, 600.0))
                        .color(c(TEXT))
                        .truncate(),
                )
                .child(text(seen).font(body(13.0, 400.0)).color(c(colour))),
        )
        .child(mini_pill(
            &format!("phone-unpair/{}", phone.id),
            if armed { "Confirm unpair" } else { "Unpair" },
            armed,
            move |st: &mut State| unpair(st, &id),
        ))
}

pub(crate) fn view(s: &State) -> El {
    let p = &s.phones;
    let mut page = col()
        .key("phones-page")
        .w_full()
        .px(24.0)
        .pt(16.0)
        .pb(24.0)
        .gap(14.0)
        .child(note(
            "phones-intro",
            "Use your wots from your phone, through a tunnel you own. Everything is encrypted \
             between your phone and this computer; the tunnel can't read it.",
        ));
    if let Some(info) = &p.info {
        page = page.child(access(s, info));
    }
    if !p.status.is_empty() {
        page = page.child(note("phones-status", &p.status).color(c(if p.status_error {
            RED
        } else {
            TEXT2
        })));
    }
    let Some(info) = &p.info else {
        return page;
    };
    if info.enabled && info.listening {
        let mut pairing = card("phones-pair-card").items_start();
        if p.link.is_some() {
            pairing = pairing
                .child(code(s, "phones-code"))
                .child(note("phones-code-note", CODE_NOTE));
        } else {
            pairing = pairing.child(pill_button(
                "phones-pair".into(),
                "Pair a phone".into(),
                true,
                pair,
            ));
        }
        page = page.child(pairing);
    }
    let mut list = card("phones-list").gap(0.0).py(4.0);
    if info.phones.is_empty() {
        list = list.child(note("phones-empty", "No paired phones yet.").py(10.0));
    }
    for (i, phone) in info.phones.iter().enumerate() {
        if i > 0 {
            list = list.child(hairline_el(&format!("phones-rule-{i}"), BORDER));
        }
        list = list.child(phone_row(s, phone));
    }
    page.child(list)
}

// ---------------------------------------------------------------- demo

fn demo_info() -> Info {
    let phone = |id: &str, name: &str, connected, last_seen_ms| Phone {
        id: id.into(),
        name: name.into(),
        connected,
        last_seen_ms,
    };
    Info {
        enabled: true,
        listening: true,
        url: "wss://wot.example.com/remote".into(),
        port: DEFAULT_PORT,
        phones: vec![
            phone("a1", "Pixel 9", true, Some(now_ms())),
            phone("b2", "Old phone", false, Some(now_ms() - 3 * 86_400_000)),
        ],
    }
}

pub(crate) fn demo_link(s: &mut State) {
    s.phones.link = Some(Link {
        url: format!(
            "wot://pair?k={}&c={}&u=wss://wot.example.com/remote",
            "A".repeat(43),
            "B".repeat(22)
        ),
        expires_at_ms: now_ms() + 600_000,
    });
}

/// A wot helping with the setup: a link, a QR code it wrote, and the pairing card.
pub(crate) fn chat_scene(s: &mut State) {
    demo_link(s);
    s.sel = Sel::Session("demo-launch".into());
    if let Some(ses) = s.session_mut("demo-launch") {
        ses.items.push(Item::Assistant {
            scan: AssistantScan::default(),
            key: "msg/phones".into(),
            turn: "phones".into(),
            text: "The tunnel works. The [setup guide](https://wot.example.com/guide) is also \
                   here:\n\n```qr\nhttps://wot.example.com/guide\n```\n\nNow scan this with the \
                   wot app:"
                .into(),
            worked_s: None,
        });
        ses.pairing = Some(("demo".into(), now_ms() + 600_000));
        ses.rebuild_item_index();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::Runtime;

    fn run(s: State) -> Runtime<State> {
        let env = rune::Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut r = Runtime::new(s, crate::view, (1280.0, 1600.0), env);
        r.poll = Some(crate::poll);
        frames(&mut r, 30);
        r
    }

    fn frames(r: &mut Runtime<State>, n: usize) {
        for _ in 0..n {
            r.frame(1.0 / 60.0);
        }
    }

    fn press(r: &mut Runtime<State>, key: &str) {
        let (x, y) = r.find(key).unwrap_or_else(|| panic!("{key} is there"));
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        frames(r, 20);
    }

    fn remote(phones: serde_json::Value) -> serde_json::Value {
        serde_json::json!({ "type": "remote", "req_id": "r", "remote": {
            "enabled": true, "listening": true, "url": "wss://x/remote", "port": 6769,
            "devices": phones,
        }})
    }

    #[test]
    fn a_new_phone_uses_up_the_code_and_keeps_what_is_being_typed() {
        let mut s = demo_state();
        assert!(handle(&mut s, &remote(serde_json::json!([]))));
        demo_link(&mut s);
        s.phones.url = TextEdit::new("typing");
        assert!(!handle(&mut s, &remote(serde_json::json!([]))));
        assert!(s.phones.link.is_some());
        let phone = serde_json::json!([{ "id": "a", "name": "Pixel", "paired_at_ms": 1 }]);
        assert!(handle(&mut s, &remote(phone)));
        assert!(s.phones.link.is_none());
        assert_eq!(s.phones.status, "Paired with Pixel.");
        assert_eq!(s.phones.url.text, "typing");
    }

    #[test]
    fn the_page_lists_phones_and_unpairing_takes_two_presses() {
        let mut s = demo_state();
        open_settings_scene(&mut s, settings_page::RailDest::Phones);
        let mut r = run(s);
        assert!(r.find("phone/a1").is_some() && r.find("phones-pair").is_some());
        press(&mut r, "phone-unpair/a1");
        assert_eq!(r.state.phones.armed, "a1");
        press(&mut r, "phone-unpair/a1");
        assert!(r.state.phones.armed.is_empty());
    }

    #[test]
    fn a_pairing_shows_its_code_in_the_chat_until_it_is_over() {
        let mut s = demo_state();
        chat_scene(&mut s);
        let mut r = run(s);
        assert!(r.find("pairing-code").is_some());
        assert!(r.find("msg/phones-qr1").is_some(), "the wot's own QR code");
        r.update(|s, _| {
            let seq = s.cur().unwrap().seq + 1;
            let done = serde_json::json!({ "type": "delta", "session": "demo-launch", "seq": seq,
                "event": { "type": "pairing_resolved", "id": "demo", "outcome": "paired",
                           "phone": "Pixel" } });
            assert!(apply_message(s, &done));
        });
        frames(&mut r, 60);
        assert!(r.find("pairing-code").is_none());
        let done = r.state.cur().unwrap().items.last().unwrap();
        assert!(matches!(done, Item::Notice { title, .. } if title == "Paired with Pixel"));
    }

    #[cfg(unix)]
    #[test]
    fn a_chat_pairing_asks_the_daemon_for_its_link_once() {
        use std::io::{BufRead, BufReader};
        let (mine, peer) = std::os::unix::net::UnixStream::pair().unwrap();
        peer.set_read_timeout(Some(std::time::Duration::from_millis(100)))
            .unwrap();
        let mut s = demo_state();
        *s.writer.lock().unwrap() = Some(mine);
        s.connected = true;
        chat_scene(&mut s);
        s.phones.link = None;
        assert!(tick(&mut s, 1.0));
        tick(&mut s, 2.0);
        let mut lines = BufReader::new(peer).lines();
        let sent: serde_json::Value =
            serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
        let op = serde_json::json!({ "type": "pair_device", "request": "demo" });
        assert_eq!(sent["op"], op);
        assert!(lines.next().unwrap().is_err(), "only once");

        let refused = serde_json::json!({ "type": "error", "req_id": sent["req_id"],
            "code": "bad_request", "message": "this pairing is over" });
        apply_message(&mut s, &refused);
        assert_eq!(s.phones.asked_error, "this pairing is over");
        assert!(s.error_note.is_empty());
    }

    #[test]
    fn links_open_and_offer_a_qr_code() {
        let mut s = demo_state();
        chat_scene(&mut s);
        let mut r = run(s);
        let link = "msg/phones-mention-0-link-4-0";
        let (x, y) = r.find(link).unwrap();
        r.pointer_move(x, y);
        frames(&mut r, 40);
        let (x, y) = r.find("link-tip-qr").expect("tip on hover");
        r.pointer_move(x, y);
        frames(&mut r, 60);
        press(&mut r, "link-tip-qr");
        assert!(r.find("link-qr-code").is_some());
        press(&mut r, "link-qr-close");
        frames(&mut r, 60);
        assert!(r.state.links.qr.is_none());

        press(&mut r, link);
        let opened = format!("{:?}", r.take_url_requests());
        assert!(opened.contains("https://wot.example.com/guide"), "{opened}");
    }
}
