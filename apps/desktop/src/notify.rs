//! System notifications (macOS, Windows, Linux) for what happens while the app is not in front:
//! a reply is finished, a wot needs an answer, a job is stuck. Nothing is posted while a window
//! has the focus, and pressing one opens its chat.
use crate::*;
use rune_notify::{Notification, Permission};

/// `desktop.json` keys; absent means on.
const ON_KEY: &str = "notifications";
const SOUND_KEY: &str = "notification_sound";
const MAX_BODY: usize = 160;

#[derive(Default)]
pub(crate) struct Notify {
    off: bool,
    silent: bool,
    /// The system blocks this app's notifications.
    pub denied: bool,
    /// Last status of each chat and job run. One seen for the first time is only noted.
    seen: HashMap<String, String>,
    /// The first list of sessions is in, so a job run that shows up stuck is news.
    runs_known: bool,
    stuck_jobs: Vec<(String, String, String)>,
    /// Chats with a notification that may still be in the system's list.
    posted: HashSet<String>,
    #[cfg(test)]
    sent: Vec<(String, String, String)>,
    #[cfg(test)]
    focused: bool,
}

/// Snapshots, tests and the offline demo never talk to the system.
fn inert() -> bool {
    cfg!(test) || rune::is_headless() || std::env::var_os("WOT_DESKTOP_NO_DAEMON").is_some()
}

/// Gives the process the identity Windows needs before it lets it post. First thing in `main`.
pub(crate) fn register() {
    #[cfg(windows)]
    {
        let mut me = rune_notify::Identity::new("dev.sheys.wot.desktop", "Wot");
        let icon = ipc::data_dir().join("wot.png");
        let png = include_bytes!("../assets/logo/wot-256.png");
        if icon.exists()
            || (std::fs::create_dir_all(ipc::data_dir()).is_ok()
                && std::fs::write(&icon, png).is_ok())
        {
            me = me.icon(icon);
        }
        // Without it there are no notifications; the app itself is fine.
        let _ = rune_notify::register(&me);
    }
}

pub(crate) fn setup(s: &mut State, waker: Waker) {
    if inert() {
        return;
    }
    let path = desktop_config_path();
    let off = |key: &str| load_desktop_string_at(&path, key).as_deref() == Some("off");
    s.notify.off = off(ON_KEY);
    s.notify.silent = off(SOUND_KEY);
    rune_notify::prepare();
    let inbox = s.inbox.clone();
    rune_notify::on_click(move |click| {
        if let Some(id) = click.get("session") {
            push_inbox(
                &inbox,
                &waker,
                serde_json::json!({ "type": "_notify_click", "session": id }),
            );
        }
    });
}

/// Ask the system whether it lets us post; the answer comes back as `_notify_permission`.
pub(crate) fn check_permission(s: &State) {
    let Some(waker) = s.updates.waker.clone().filter(|_| !inert()) else {
        return;
    };
    let inbox = s.inbox.clone();
    rune_notify::permission(move |p| {
        push_inbox(
            &inbox,
            &waker,
            serde_json::json!({ "type": "_notify_permission", "denied": p == Permission::Denied }),
        );
    });
}

/// `_notify_*` messages from the callbacks above.
pub(crate) fn apply(s: &mut State, msg: &serde_json::Value) -> bool {
    if get_str(msg, "type") == "_notify_permission" {
        s.notify.denied = get(msg, "denied").as_bool().unwrap_or(false);
        return true;
    }
    let id = get_str(msg, "session");
    if s.settings_open {
        settings_page::close(s);
    }
    open_session_by_id(s, &id);
    if !inert() {
        rune_notify::bring_to_front();
    }
    true
}

pub(crate) fn is_on(s: &State) -> bool {
    !s.notify.off
}

pub(crate) fn has_sound(s: &State) -> bool {
    !s.notify.silent
}

fn save(s: &mut State, key: &str, on: bool) {
    if inert() {
        return;
    }
    let value = (!on).then_some("off");
    if let Err(e) = save_desktop_string_at(&desktop_config_path(), key, value) {
        set_error_note(s, format!("Couldn't save the notification setting: {e}"));
    }
}

pub(crate) fn set_on(s: &mut State, on: bool) {
    s.notify.off = !on;
    save(s, ON_KEY, on);
    if on && !inert() {
        // The system asks once; better here than at the first finished reply.
        rune_notify::request_permission(|_| {});
    }
}

pub(crate) fn set_sound(s: &mut State, on: bool) {
    s.notify.silent = !on;
    save(s, SOUND_KEY, on);
}

/// A job run in a `sessions` reply. Runs are not chats, and only a stuck one needs the user.
pub(crate) fn job_run(s: &mut State, sum: &serde_json::Value) {
    let (id, status) = (get_str(sum, "id"), get_str(sum, "status"));
    let before = s.notify.seen.insert(id.clone(), status.clone());
    let news = before.as_deref() != Some("paused") && (before.is_some() || s.notify.runs_known);
    if status == "paused" && news {
        let bot = s.bot_label(&get_str(sum, "bot"));
        let body = "A job stopped and needs you.".to_string();
        s.notify.stuck_jobs.push((id, bot, body));
    }
}

/// The whole `sessions` reply is in.
pub(crate) fn listed(s: &mut State, ids: &HashSet<String>) {
    s.notify.runs_known = true;
    s.notify.seen.retain(|id, _| ids.contains(id));
}

/// What a change of status is worth telling, if anything.
fn news(s: &State, ses: &Session, before: &str) -> Option<String> {
    match ses.status.as_str() {
        "awaiting_approval" if before != "awaiting_approval" => {
            Some(match (ses.approvals.last(), ses.secrets.last()) {
                (Some(a), _) => match approval_command(a) {
                    Some((_, cmd, _)) => format!("Needs your OK to run: {cmd}"),
                    None => format!("Needs your OK: {}", a.summary),
                },
                (None, Some(r)) => format!("Asks you for a secret: {}", r.name),
                _ => "Needs your OK.".to_string(),
            })
        }
        "paused" if before == "running" => Some("Paused and waiting for you.".to_string()),
        "idle" if before == "running" => {
            // Another turn follows by itself, or the answer goes to another wot.
            if ses.peer.is_some()
                || !ses.queue.is_empty()
                || activity::has_running_agents(s, &ses.id)
            {
                return None;
            }
            match ses.items.last() {
                Some(Item::Notice { kind, title, .. }) if kind == "error" => {
                    Some(format!("Couldn't finish: {title}"))
                }
                _ => match shell::latest_line(ses) {
                    Some(line) if !line.starts_with("You: ") => Some(line),
                    _ => Some("Finished.".to_string()),
                },
            }
        }
        _ => None,
    }
}

/// Title of the chat or coding agent, or the wot's name in its own conversation.
fn title(s: &State, ses: &Session) -> String {
    ses.title
        .clone()
        .filter(|t| matches!(ses.kind.as_deref(), Some("chat" | "work")) && !t.trim().is_empty())
        .unwrap_or_else(|| s.bot_label(&ses.bot))
}

/// Every poll, after the daemon's messages are folded in: compare each chat's status with the
/// last one and post what is new.
pub(crate) fn tick(s: &mut State) {
    let mut due = std::mem::take(&mut s.notify.stuck_jobs);
    let mut moved: Vec<(String, String)> = Vec::new();
    for ses in s.sessions.iter().filter(|x| !x.status.is_empty()) {
        let before = s.notify.seen.get(&ses.id);
        if before.is_some_and(|b| *b == ses.status) {
            continue;
        }
        if let Some(body) = before.and_then(|b| news(s, ses, b)) {
            due.push((ses.id.clone(), title(s, ses), body));
        }
        moved.push((ses.id.clone(), ses.status.clone()));
    }
    s.notify.seen.extend(moved);
    if due.is_empty() && s.notify.posted.is_empty() {
        return;
    }
    if focused(s) {
        // Seen now: take it out of the system's list.
        if let Some(id) = s.cur().map(|x| x.id.clone())
            && s.notify.posted.remove(&id)
            && !inert()
        {
            rune_notify::remove(&[&id]);
        }
        return;
    }
    if s.notify.off || (s.demo && !cfg!(test)) {
        return;
    }
    for (id, title, body) in due {
        post(s, id, title, body);
    }
}

fn focused(_s: &State) -> bool {
    #[cfg(test)]
    return _s.notify.focused;
    #[cfg(not(test))]
    return !inert() && rune_notify::app_focused();
}

fn post(s: &mut State, id: String, title: String, body: String) {
    // One line, short: these show on a locked screen's edge, not in a reader.
    let mut line = body.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() > MAX_BODY {
        line = line.chars().take(MAX_BODY - 1).collect::<String>() + "\u{2026}";
    }
    #[cfg(test)]
    s.notify
        .sent
        .push((id.clone(), title.clone(), line.clone()));
    if !inert() {
        if rune_notify::available() {
            // The chat's id: a newer one replaces the older.
            rune_notify::post(
                &Notification::new(id.clone(), title)
                    .body(line)
                    .info("session", id.clone())
                    .sound(!s.notify.silent),
            );
        } else {
            post_unbundled(title, line, !s.notify.silent);
        }
    }
    s.notify.posted.insert(id);
}

/// macOS lets only a bundled `.app` post; for a bare binary (`cargo run`, `just install`) the
/// system's own script host does it. Its notifications can't be pressed to open the chat.
#[cfg(target_os = "macos")]
fn post_unbundled(title: String, body: String, sound: bool) {
    let show = if sound {
        "display notification (item 2 of argv) with title (item 1 of argv) sound name \"default\""
    } else {
        "display notification (item 2 of argv) with title (item 1 of argv)"
    };
    std::thread::spawn(move || {
        // The text goes in as arguments, never as script.
        let _ = std::process::Command::new("/usr/bin/osascript")
            .args(["-e", "on run argv", "-e", show, "-e", "end run", "--"])
            .args([title, body])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    });
}

#[cfg(not(target_os = "macos"))]
fn post_unbundled(_title: String, _body: String, _sound: bool) {}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(status: &str) -> State {
        let mut s = demo_state();
        s.sessions = vec![Session {
            id: "c1".into(),
            bot: "data-bot".into(),
            kind: Some("chat".into()),
            title: Some("Churn by plan".into()),
            status: status.into(),
            ..Default::default()
        }];
        tick(&mut s);
        s
    }

    fn to(s: &mut State, status: &str) {
        s.sessions[0].status = status.into();
        tick(s);
    }

    fn say(s: &mut State, text: &str) {
        s.sessions[0].items.push(Item::Assistant {
            scan: scan_of(text),
            key: "k".into(),
            turn: "t".into(),
            text: text.into(),
            worked_s: None,
        });
    }

    #[test]
    fn a_finished_reply_is_told_once_and_only_in_the_background() {
        let mut s = with("idle");
        assert!(s.notify.sent.is_empty(), "the first look is not news");
        to(&mut s, "running");
        say(&mut s, "**Done.** Churn is down\nmore");
        to(&mut s, "idle");
        tick(&mut s);
        assert_eq!(
            s.notify.sent,
            [(
                "c1".to_string(),
                "Churn by plan".to_string(),
                "Done. Churn is down".to_string()
            )]
        );
        s.notify.focused = true;
        to(&mut s, "running");
        to(&mut s, "idle");
        s.notify.focused = false;
        tick(&mut s);
        assert_eq!(s.notify.sent.len(), 1, "seen on screen is not told later");
        s.notify.off = true;
        to(&mut s, "running");
        to(&mut s, "idle");
        assert_eq!(s.notify.sent.len(), 1, "switched off");
    }

    #[test]
    fn a_question_is_told_and_a_queued_turn_is_not() {
        let mut s = with("running");
        to(&mut s, "awaiting_approval");
        assert_eq!(s.notify.sent[0].2, "Needs your OK.");
        to(&mut s, "running");
        s.sessions[0].queue.push(QueuedMsg {
            id: "q".into(),
            text: "next".into(),
            ..Default::default()
        });
        to(&mut s, "idle");
        assert_eq!(s.notify.sent.len(), 1, "the next turn starts by itself");
    }

    #[test]
    fn a_stuck_job_is_told_but_not_an_old_one() {
        let mut s = with("idle");
        let run = |id: &str, status: &str| serde_json::json!({ "id": id, "bot": "data-bot", "kind": "job", "status": status });
        job_run(&mut s, &run("old", "paused"));
        listed(&mut s, &HashSet::from(["old".to_string(), "c1".into()]));
        tick(&mut s);
        assert!(s.notify.sent.is_empty());
        job_run(&mut s, &run("new", "paused"));
        job_run(&mut s, &run("old", "paused"));
        tick(&mut s);
        assert_eq!(s.notify.sent.len(), 1);
        assert_eq!(s.notify.sent[0].0, "new");
    }

    #[test]
    fn pressing_one_opens_its_chat() {
        let mut s = with("idle");
        s.settings_open = true;
        new_chat(&mut s);
        apply_message(
            &mut s,
            &serde_json::json!({ "type": "_notify_click", "session": "c1" }),
        );
        assert!(matches!(&s.sel, Sel::Session(id) if id == "c1"));
        assert!(!s.settings_open);
    }
}
