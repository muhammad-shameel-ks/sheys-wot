//! Updates page + update-available popup.
//!
//! The updater mechanics live in `updates.rs`; this module owns the UI state
//! (`UpdatesState`), folds the background `_update` events, renders the page
//! and the popup, and launches the background check/install threads.

use crate::updates::{self, APP_VERSION, Release};
use crate::*;
use rune::tok::motion;
use serde_json::Value;

/// What the updater is doing right now.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Phase {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available,
    Downloading,
    Verifying,
    Installing,
    RestartingDaemon,
    Installed,
    Failed,
}

impl Phase {
    /// A check or install is in flight: buttons stay disabled.
    fn busy(self) -> bool {
        matches!(
            self,
            Phase::Checking
                | Phase::Downloading
                | Phase::Verifying
                | Phase::Installing
                | Phase::RestartingDaemon
        )
    }

    /// An install is in flight or finished and waiting for the relaunch.
    fn active_install(self) -> bool {
        matches!(
            self,
            Phase::Downloading
                | Phase::Verifying
                | Phase::Installing
                | Phase::RestartingDaemon
                | Phase::Installed
        )
    }

    fn label(self) -> Option<&'static str> {
        match self {
            Phase::Checking => Some("Checking for updates…"),
            Phase::Downloading => Some("Downloading the update…"),
            Phase::Verifying => Some("Verifying checksums and unpacking…"),
            Phase::Installing => Some("Installing the update…"),
            Phase::RestartingDaemon => Some("Restarting the daemon…"),
            _ => None,
        }
    }
}

pub struct UpdatesState {
    pub phase: Phase,
    /// Newest release found by the last successful check (kept for its
    /// changelog when it matches or is newer than this build).
    pub release: Option<Release>,
    /// Error or completion message.
    pub status: String,
    pub status_error: bool,
    /// "Update available" popup currently showing.
    pub popup_open: bool,
    /// Version already surfaced (or dismissed) in this session, so a manual
    /// re-check never reopens the popup for the same release.
    pub popup_seen: Option<String>,
    /// Version the user dismissed with "Later" (persisted in desktop.json).
    pub dismissed_version: Option<String>,
    /// A successful update installed the binaries; the app should relaunch
    /// (or hand off to the Windows helper) on the next poll.
    pub relaunch_pending: bool,
    /// Rune's wake callback for background check/install threads; `None` in
    /// headless tests/demo mode.
    pub waker: Option<Waker>,
}

impl Default for UpdatesState {
    fn default() -> Self {
        Self {
            phase: Phase::Idle,
            release: None,
            status: String::new(),
            status_error: false,
            popup_open: false,
            popup_seen: None,
            dismissed_version: None,
            relaunch_pending: false,
            waker: None,
        }
    }
}

// ---------------------------------------------------------------- persistence

/// Load the dismissed update version from `<config>/desktop.json`.
pub fn load_persisted(s: &mut State) {
    s.updates.dismissed_version =
        crate::load_desktop_string_at(&crate::desktop_config_path(), "dismissed_update");
}

fn persist_dismissed(version: &str) {
    if cfg!(test) || rune::is_headless() || std::env::var_os("WOT_DESKTOP_NO_DAEMON").is_some() {
        return;
    }
    let _ = crate::save_desktop_string_at(
        &crate::desktop_config_path(),
        "dismissed_update",
        Some(version),
    );
}

// ---------------------------------------------------------------- actions

/// Dismiss the popup for this release ("Later") and remember it.
pub fn dismiss_popup(s: &mut State) {
    s.updates.popup_open = false;
    if let Some(ver) = s.updates.release.as_ref().map(|r| r.version.clone()) {
        s.updates.popup_seen = Some(ver.clone());
        s.updates.dismissed_version = Some(ver.clone());
        persist_dismissed(&ver);
    }
}

/// Close the popup for this session only (Escape / outside press): it
/// never writes `dismissed_version`, so the release is offered again next
/// launch; the session's `popup_seen` keeps a re-check from nagging.
pub fn hide_popup(s: &mut State) {
    s.updates.popup_open = false;
    if let Some(ver) = s.updates.release.as_ref().map(|r| r.version.clone()) {
        s.updates.popup_seen = Some(ver);
    }
}

/// Popup "View details": close the popup and open Settings on Updates.
pub fn view_details(s: &mut State) {
    s.updates.popup_open = false;
    settings_page::open_at(s, settings_page::RailDest::Updates);
}

/// Popup "Install update": open Settings on Updates so progress is visible
/// and start the installer.
pub fn install_from_popup(s: &mut State) {
    s.updates.popup_open = false;
    settings_page::open_at(s, settings_page::RailDest::Updates);
    start_install(s);
}

/// User pressed "Check for updates" (or the page opened for the first time).
pub fn check_now(s: &mut State) {
    if s.updates.phase.busy() || s.updates.phase == Phase::Installed {
        return;
    }
    let Some(waker) = s.updates.waker.clone() else {
        // Headless/demo mode: no network thread attached.
        return;
    };
    s.updates.phase = Phase::Checking;
    s.updates.status.clear();
    s.updates.status_error = false;
    let inbox = s.inbox.clone();
    std::thread::spawn(move || updates::check_and_push(&inbox, &waker));
}

/// Start installing the release currently offered, on a background thread.
pub fn start_install(s: &mut State) {
    if s.updates.phase.active_install() {
        return;
    }
    let Some(rel) = s.updates.release.clone() else {
        return;
    };
    if !updates::version_gt(&rel.version, APP_VERSION) {
        return;
    }
    let Some(waker) = s.updates.waker.clone() else {
        s.updates.status = "The updater isn't available in this mode.".into();
        s.updates.status_error = true;
        return;
    };
    s.updates.popup_open = false;
    s.updates.phase = Phase::Downloading;
    s.updates.status.clear();
    s.updates.status_error = false;
    let inbox = s.inbox.clone();
    std::thread::spawn(move || updates::install_and_push(rel, &inbox, &waker));
}

/// Page transition hook: auto-check once on first open, hide any popup.
pub fn on_open(s: &mut State) {
    s.updates.popup_open = false;
    if s.updates.phase == Phase::Idle && s.updates.waker.is_some() {
        check_now(s);
    }
}

fn release_from_msg(msg: &Value) -> Release {
    let version = get_str(msg, "version");
    let tag = get_str(msg, "tag");
    Release {
        tag: if tag.is_empty() {
            format!("v{version}")
        } else {
            tag
        },
        version,
        published_at: get_str(msg, "published_at"),
        notes: get_str(msg, "notes"),
    }
}

/// Fold one background `_update` event. Returns whether anything visible
/// changed.
pub fn handle_update(s: &mut State, msg: &Value) -> bool {
    if get_str(msg, "type") != "_update" {
        return false;
    }
    let state = get_str(msg, "state");
    match state.as_str() {
        "available" => {
            if s.updates.phase.active_install() {
                return false;
            }
            let rel = release_from_msg(msg);
            if updates::version_gt(&rel.version, APP_VERSION) {
                let version = rel.version.clone();
                s.updates.release = Some(rel);
                s.updates.phase = Phase::Available;
                s.updates.status.clear();
                s.updates.status_error = false;
                let dismissed = s.updates.dismissed_version.as_deref() == Some(version.as_str());
                let seen = s.updates.popup_seen.as_deref() == Some(version.as_str());
                if !dismissed && !seen {
                    if !settings_page::on_page(s, settings_page::RailDest::Updates) {
                        s.updates.popup_open = true;
                    }
                    s.updates.popup_seen = Some(version);
                }
            } else {
                s.updates.phase = Phase::UpToDate;
                s.updates.status.clear();
                s.updates.status_error = false;
                s.updates.release = (rel.version == APP_VERSION).then_some(rel);
            }
            true
        }
        "up_to_date" => {
            if s.updates.phase.active_install() {
                return false;
            }
            let rel = release_from_msg(msg);
            s.updates.phase = Phase::UpToDate;
            s.updates.status.clear();
            s.updates.status_error = false;
            s.updates.release = (rel.version == APP_VERSION).then_some(rel);
            true
        }
        "check_failed" => {
            if s.updates.phase.active_install() {
                return false;
            }
            s.updates.phase = Phase::Failed;
            s.updates.status = get_str(msg, "message");
            s.updates.status_error = true;
            true
        }
        "downloading" | "verifying" | "installing" | "restarting_daemon" => {
            s.updates.phase = match state.as_str() {
                "downloading" => Phase::Downloading,
                "verifying" => Phase::Verifying,
                "installing" => Phase::Installing,
                _ => Phase::RestartingDaemon,
            };
            s.updates.status.clear();
            s.updates.status_error = false;
            true
        }
        "installed" => {
            s.updates.phase = Phase::Installed;
            s.updates.status = get_str(msg, "message");
            s.updates.status_error = false;
            s.updates.popup_open = false;
            s.updates.relaunch_pending = true;
            true
        }
        "install_failed" => {
            s.updates.phase = Phase::Failed;
            s.updates.status = get_str(msg, "message");
            s.updates.status_error = true;
            true
        }
        _ => false,
    }
}

// ---------------------------------------------------------------- shared pieces

/// Pill action button with a truthful disabled state (no role, no handler).
fn action_pill(
    key: &str,
    label: &str,
    primary: bool,
    enabled: bool,
    on_press: impl Fn(&mut State) + 'static,
) -> El {
    let (fill, fg, border, hover) = if !enabled {
        (c(SURFACE2), c(TEXT3), c(BORDER2), c(SURFACE2))
    } else if primary {
        (c("#f5f5f5"), c("#111111"), c("#f5f5f5"), c("#ffffff"))
    } else {
        (c("#1a1a1a"), c(TEXT), c(BORDER3), c(SURFACE2))
    };
    let mut btn = el()
        .key(key.to_string())
        .h(36.0)
        .px(16.0)
        .center()
        .radius(R_CONTROL)
        .fill(fill)
        .border(1.0, border)
        .motion(motion::SNAP)
        .shrink();
    if enabled {
        btn = btn
            .role("button")
            .label(label.to_string())
            .hover_fill(hover)
            .press_scale(0.97)
            .token_press_motion(motion::INSTANT, motion::SNAP)
            .on_press(on_press);
    }
    btn.child(
        text(label.to_string())
            .font(body(13.5, 600.0))
            .color(fg)
            .shrink()
            .min_w(0.0)
            .truncate(),
    )
}

fn short_date(published_at: &str) -> String {
    published_at
        .split('T')
        .next()
        .unwrap_or(published_at)
        .to_string()
}

// ---------------------------------------------------------------- popup

/// The "Update available" popup card (pinned top-right by `main::view`).
pub fn popup_view(s: &State) -> El {
    let Some(rel) = s.updates.release.as_ref() else {
        return el().key("update-popup-empty");
    };
    let preview = updates::changelog_preview(&rel.notes, 150);
    let preview = if preview.is_empty() {
        "A new version is ready to install.".to_string()
    } else {
        preview
    };
    let mut card = col()
        .key("update-popup")
        .w(340.0)
        .radius(R_MENU)
        .fill(c(SURFACE2))
        .border(1.0, c(BORDER2))
        .shadow(8.0, 24.0, c("#00000088"))
        .px(16.0)
        .py(14.0)
        .gap(10.0)
        .transition(enter_snap())
        .motion(motion::POP)
        .enter_in_instant();

    let head = row()
        .key("update-popup-head")
        .w_full()
        .gap(10.0)
        .center_y()
        .child(
            el().key("update-popup-icon-box")
                .size(30.0, 30.0)
                .center()
                .radius(R_CONTROL)
                .fill(c(SURFACE))
                .border(1.0, c(BORDER3))
                .shrink()
                .child(icons::icon(
                    "update-popup-icon",
                    icons::Icon::ArrowUp,
                    16.0,
                    c(TEXT),
                )),
        )
        .child(
            col()
                .key("update-popup-titles")
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(1.0)
                .child(
                    text("Update available".to_string())
                        .key("update-popup-title")
                        .font(body(14.0, 600.0))
                        .color(c(TEXT)),
                )
                .child(
                    text(format!("v{} · you're on v{APP_VERSION}", rel.version))
                        .key("update-popup-version")
                        .font(body(13.0, 400.0))
                        .color(c(TEXT3))
                        .truncate(),
                ),
        )
        .child(
            el().key("update-popup-close")
                .role("button")
                .label("Dismiss update".to_string())
                .help("Dismiss update")
                .size(28.0, 28.0)
                .center()
                .radius(R_CHIP)
                .fill(c(SURFACE))
                .border(1.0, c(BORDER2))
                .hover_fill(c(BUBBLE_BOT))
                .press_scale(0.97)
                .token_press_motion(motion::INSTANT, motion::SNAP)
                .motion(motion::SNAP)
                .shrink()
                .on_press(|st: &mut State| dismiss_popup(st))
                .child(icons::icon(
                    "update-popup-close-icon",
                    icons::Icon::X,
                    14.0,
                    c(TEXT2),
                )),
        );
    card = card.child(head);

    card = card
        .child(
            text("What's new".to_string())
                .key("update-popup-whatsnew")
                .font(body(12.5, 600.0))
                .color(c(TEXT3)),
        )
        .child(rich_text(&preview, c(TEXT2), body(13.0, 400.0)).key("update-popup-preview"))
        .child(
            row()
                .key("update-popup-actions")
                .w_full()
                .gap(8.0)
                .center_y()
                .child(action_pill(
                    "update-popup-details",
                    "View details",
                    false,
                    true,
                    |st: &mut State| view_details(st),
                ))
                .child(el().key("update-popup-spacer").grow(1.0))
                .child(action_pill(
                    "update-popup-install",
                    "Install update",
                    true,
                    true,
                    |st: &mut State| install_from_popup(st),
                )),
        );
    card
}

// ---------------------------------------------------------------- page

pub fn view(s: &State) -> El {
    let phase = s.updates.phase;
    let release = s.updates.release.as_ref();
    let newer = release.filter(|r| updates::version_gt(&r.version, APP_VERSION));
    let notes_rel = release.filter(|r| {
        !r.notes.trim().is_empty()
            && (updates::version_gt(&r.version, APP_VERSION) || r.version == APP_VERSION)
    });
    let daemon = if s.connected && !s.daemon_version.is_empty() {
        format!("wotd v{}", s.daemon_version)
    } else {
        "wotd not connected".to_string()
    };
    let can_check = !phase.busy() && phase != Phase::Installed;
    let can_install = newer.is_some() && !phase.active_install();

    let mut page = col()
        .key("updates-page")
        .w_full()
        .px(24.0)
        .pt(16.0)
        .pb(24.0)
        .gap(16.0);

    // ---- installed version card
    let mut version_card = col()
        .key("updates-version-card")
        .w_full()
        .radius(R_CARD)
        .fill(c(SURFACE))
        .border(1.0, c(BORDER2))
        .px(18.0)
        .py(16.0)
        .gap(10.0)
        .transition(enter_snap())
        .enter_in_instant()
        .child(
            row()
                .key("updates-version-row")
                .w_full()
                .flex_wrap()
                .gap(12.0)
                .center_y()
                .child(
                    el().key("updates-hero-icon-box")
                        .size(36.0, 36.0)
                        .center()
                        .radius(R_CARD)
                        .fill(c(SURFACE2))
                        .border(1.0, c(BORDER3))
                        .shrink()
                        .child(icons::icon(
                            "updates-hero-icon",
                            icons::Icon::ArrowUp,
                            18.0,
                            c(TEXT2),
                        )),
                )
                .child(
                    col()
                        .key("updates-version-texts")
                        .grow(1.0)
                        .shrink()
                        .min_w(120.0)
                        .gap(1.0)
                        .child(
                            text("Wot Desktop".to_string())
                                .key("updates-app-name")
                                .font(body(13.0, 500.0))
                                .color(c(TEXT3)),
                        )
                        .child(
                            text(format!("v{APP_VERSION}"))
                                .key("updates-version")
                                .font(body(20.0, 600.0))
                                .color(c(TEXT)),
                        ),
                )
                .child(action_pill(
                    "updates-check-btn",
                    if phase == Phase::Checking {
                        "Checking…"
                    } else {
                        "Check for updates"
                    },
                    false,
                    can_check,
                    |st: &mut State| check_now(st),
                )),
        )
        .child(
            row()
                .key("updates-runtime-row")
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    text(daemon)
                        .key("updates-daemon-version")
                        .font(body(13.0, 400.0))
                        .color(c(TEXT3)),
                )
                .child(
                    text("·".to_string())
                        .font(body(13.0, 400.0))
                        .color(c(MUTED)),
                )
                .child(
                    text("Installs the app, wot and wotd together.".to_string())
                        .key("updates-runtime-note")
                        .font(body(13.0, 400.0))
                        .color(c(TEXT3))
                        .grow(1.0)
                        .wrap()
                        .shrink()
                        .min_w(0.0),
                ),
        );

    if let Some(label) = phase.label() {
        version_card = version_card.child(
            text(label.to_string())
                .key("updates-status")
                .font(body(13.0, 500.0))
                .color(c(TEXT2))
                .w_full(),
        );
    } else if phase == Phase::UpToDate {
        version_card = version_card.child(
            text(format!("You're up to date (v{APP_VERSION})."))
                .key("updates-status")
                .font(body(13.0, 500.0))
                .color(c(GREEN_OK))
                .w_full(),
        );
    } else if phase == Phase::Installed {
        let msg = if s.updates.status.is_empty() {
            "Updated — restarting the app…".to_string()
        } else {
            s.updates.status.clone()
        };
        version_card = version_card.child(
            text(msg)
                .key("updates-status")
                .font(body(13.0, 500.0))
                .color(c(GREEN_OK))
                .w_full(),
        );
    } else if phase == Phase::Failed && !s.updates.status.is_empty() {
        version_card = version_card.child(
            text(s.updates.status.clone())
                .key("updates-status")
                .font(body(13.0, 500.0))
                .color(c(RED))
                .w_full(),
        );
    } else if phase == Phase::Idle {
        version_card = version_card.child(
            text("Check for updates to see if a newer release is available.".to_string())
                .key("updates-status")
                .font(body(13.0, 400.0))
                .color(c(TEXT2))
                .w_full(),
        );
    }
    page = page.child(version_card);

    // ---- available release card
    if let Some(rel) = newer {
        let mut card = col()
            .key("updates-available-card")
            .w_full()
            .radius(R_CARD)
            .fill(c(SURFACE))
            .border(1.0, c(BORDER3))
            .px(18.0)
            .py(16.0)
            .gap(10.0)
            .transition(enter_snap())
            .enter_in_instant()
            .child(
                row()
                    .key("updates-available-head")
                    .w_full()
                    .gap(8.0)
                    .center_y()
                    .child(
                        text(format!("Update available · v{}", rel.version))
                            .key("updates-available-title")
                            .font(body(15.0, 600.0))
                            .color(c(TEXT))
                            .grow(1.0)
                            .shrink()
                            .min_w(0.0)
                            .truncate(),
                    ),
            )
            .child(
                text(
                    "Installing replaces the desktop app, wot and wotd, restarts the daemon \
                         and reopens the app. Your wots, chats and settings are kept."
                        .to_string(),
                )
                .key("updates-available-summary")
                .font(body(13.0, 400.0))
                .color(c(TEXT2))
                .w_full()
                .wrap()
                .shrink()
                .min_w(0.0),
            );
        if !rel.published_at.is_empty() {
            card = card.child(
                text(format!("Published {}", short_date(&rel.published_at)))
                    .key("updates-published")
                    .font(body(13.0, 400.0))
                    .color(c(TEXT3)),
            );
        }
        let install_label = if phase.active_install() {
            "Installing…"
        } else {
            "Install update"
        };
        card = card.child(
            row()
                .key("updates-actions")
                .w_full()
                .gap(8.0)
                .center_y()
                .child(action_pill(
                    "updates-install-btn",
                    install_label,
                    true,
                    can_install,
                    |st: &mut State| start_install(st),
                )),
        );
        page = page.child(card);
    }

    // ---- changelog card
    if let Some(rel) = notes_rel {
        let card = col()
            .key("updates-changelog-card")
            .w_full()
            .radius(R_CARD)
            .fill(c(SURFACE))
            .border(1.0, c(BORDER2))
            .px(18.0)
            .py(16.0)
            .gap(10.0)
            .transition(enter_snap())
            .enter_in_instant()
            .child(
                text(format!("What's new in v{}", rel.version))
                    .key("updates-changelog-title")
                    .font(body(14.0, 600.0))
                    .color(c(TEXT)),
            )
            .child(
                col()
                    .key("updates-changelog-body")
                    .w_full()
                    .child(markdown::render_markdown(&rel.notes)),
            );
        page = page.child(card);
    }

    page = page.child(
        text(
            "Updates are checked in the background against GitHub releases. The released \
             changelog is shown here before you install."
                .to_string(),
        )
        .key("updates-footnote")
        .font(body(13.0, 400.0))
        .color(c(TEXT3))
        .w_full()
        .wrap()
        .shrink()
        .min_w(0.0),
    );
    page
}

// ---------------------------------------------------------------- demo scenes

fn demo_release() -> Release {
    Release {
        version: "0.2.0".to_string(),
        tag: "v0.2.0".to_string(),
        published_at: "2026-12-20T10:00:00Z".to_string(),
        notes: "### Added\n\n- Desktop **Updates** page with an in-app updater (desktop app, wot and wotd) and daemon restart.\n- An update-available popup with the release changelog.\n\n### Fixed\n\n- Assorted rough edges.\n".to_string(),
    }
}

/// `--scene updates`: Settings open on the Updates rail destination showing
/// an available release.
pub fn demo_scene(s: &mut State) {
    s.settings_open = true;
    s.last_settings_open = true;
    settings_page::select_dest(s, settings_page::RailDest::Updates);
    s.updates.phase = Phase::Available;
    s.updates.release = Some(demo_release());
    s.updates.status.clear();
    s.updates.status_error = false;
}

/// `--scene updates-popup`: the update-available popup over the chat.
pub fn demo_popup_scene(s: &mut State) {
    s.settings_open = false;
    s.last_settings_open = false;
    s.updates.phase = Phase::Available;
    s.updates.release = Some(demo_release());
    s.updates.popup_open = true;
    s.updates.popup_seen = Some("0.2.0".to_string());
}

// ---------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;

    fn rt_at(state: State, w: f32, h: f32) -> rune::Runtime<State> {
        let mut r = rune::Runtime::new(
            state,
            crate::view,
            (w, h),
            rune::Env {
                system_dark: true,
                scale: 2.0,
            },
        );
        r.poll = Some(crate::poll);
        r
    }

    fn rt_with(state: State) -> rune::Runtime<State> {
        rt_at(state, 1280.0, 800.0)
    }

    fn available_msg() -> Value {
        serde_json::json!({
            "type": "_update",
            "state": "available",
            "version": "9.9.9",
            "tag": "v9.9.9",
            "published_at": "2026-12-20T10:00:00Z",
            "notes": "### Added\n\n- Shiny updater\n"
        })
    }

    fn tap(r: &mut rune::Runtime<State>, key: &str) {
        let (x, y) = r.find(key).unwrap_or_else(|| panic!("{key} present"));
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        for _ in 0..4 {
            r.frame(1.0 / 60.0);
        }
    }

    #[test]
    fn available_event_opens_popup_once_and_respects_dismissal() {
        let mut s = crate::demo_state();
        assert!(handle_update(&mut s, &available_msg()));
        assert_eq!(s.updates.phase, Phase::Available);
        assert_eq!(s.updates.release.as_ref().unwrap().version, "9.9.9");
        assert!(s.updates.popup_open, "popup opens for a newer release");
        // A re-check reporting the same release does not nag again.
        s.updates.popup_open = false;
        assert!(handle_update(&mut s, &available_msg()));
        assert!(!s.updates.popup_open, "popup not reopened this session");

        // A fresh session with the version already dismissed stays quiet.
        let mut s2 = crate::demo_state();
        s2.updates.dismissed_version = Some("9.9.9".to_string());
        assert!(handle_update(&mut s2, &available_msg()));
        assert!(!s2.updates.popup_open, "dismissed version stays dismissed");

        // Older/equal release: up to date, never available.
        let mut s3 = crate::demo_state();
        let msg = serde_json::json!({
            "type": "_update", "state": "available",
            "version": crate::updates::APP_VERSION, "tag": "v0",
            "published_at": "", "notes": ""
        });
        assert!(handle_update(&mut s3, &msg));
        assert_eq!(s3.updates.phase, Phase::UpToDate);
        assert!(!s3.updates.popup_open);
    }

    #[test]
    fn up_to_date_keeps_current_changelog_only_when_versions_match() {
        let mut s = crate::demo_state();
        let msg = serde_json::json!({
            "type": "_update", "state": "up_to_date",
            "version": crate::updates::APP_VERSION, "tag": "v",
            "published_at": "2026-12-16T00:00:00Z",
            "notes": "### Added\n\n- Current notes\n"
        });
        assert!(handle_update(&mut s, &msg));
        assert_eq!(s.updates.phase, Phase::UpToDate);
        assert!(
            s.updates
                .release
                .as_ref()
                .is_some_and(|r| r.notes.contains("Current notes"))
        );

        let older = serde_json::json!({
            "type": "_update", "state": "up_to_date",
            "version": "0.0.1", "tag": "v0.0.1",
            "published_at": "", "notes": "old"
        });
        assert!(handle_update(&mut s, &older));
        assert!(
            s.updates.release.is_none(),
            "older latest has no changelog card"
        );
    }

    #[test]
    fn install_stage_events_update_phase_and_ignore_late_check_results() {
        let mut s = crate::demo_state();
        handle_update(&mut s, &available_msg());
        for (state, phase) in [
            ("downloading", Phase::Downloading),
            ("verifying", Phase::Verifying),
            ("installing", Phase::Installing),
            ("restarting_daemon", Phase::RestartingDaemon),
        ] {
            assert!(handle_update(
                &mut s,
                &serde_json::json!({ "type": "_update", "state": state })
            ));
            assert_eq!(s.updates.phase, phase);
            // A background check landing mid-install must not clobber it.
            assert!(!handle_update(&mut s, &available_msg()));
            assert_eq!(s.updates.phase, phase);
        }
        let failed = serde_json::json!({
            "type": "_update", "state": "install_failed", "message": "Update failed: disk full"
        });
        assert!(handle_update(&mut s, &failed));
        assert_eq!(s.updates.phase, Phase::Failed);
        assert!(s.updates.status_error);
        assert!(s.updates.status.contains("disk full"));
        assert!(!s.updates.relaunch_pending);

        let installed = serde_json::json!({
            "type": "_update", "state": "installed",
            "message": "Updated to v9.9.9 — reopening the app…"
        });
        assert!(handle_update(&mut s, &installed));
        assert_eq!(s.updates.phase, Phase::Installed);
        assert!(s.updates.relaunch_pending);
        assert!(!s.updates.popup_open);
    }

    #[test]
    fn check_failed_sets_error_without_popup() {
        let mut s = crate::demo_state();
        let msg = serde_json::json!({
            "type": "_update", "state": "check_failed", "message": "network unreachable"
        });
        assert!(handle_update(&mut s, &msg));
        assert_eq!(s.updates.phase, Phase::Failed);
        assert!(s.updates.status_error);
        assert_eq!(s.updates.status, "network unreachable");
        assert!(!s.updates.popup_open);
    }

    #[test]
    fn updates_page_renders_release_and_changelog() {
        let mut s = crate::demo_state();
        demo_scene(&mut s);
        let mut r = rt_with(s);
        r.frame(0.0);
        for _ in 0..4 {
            r.frame(1.0 / 60.0);
        }
        assert!(r.find("updates-page").is_some());
        assert_eq!(
            r.elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some("updates-version") && !e.exiting)
                .and_then(|e| e.text),
            Some(format!("v{}", crate::updates::APP_VERSION))
        );
        assert!(r.find("updates-install-btn").is_some(), "install button");
        assert!(
            r.find("updates-changelog-body").is_some(),
            "release changelog rendered"
        );
        assert!(r.find("updates-changelog-title").is_some());
        assert!(r.state.settings_open, "Updates lives inside Settings");
        assert_eq!(
            settings_page::selected_dest(&r.state),
            settings_page::RailDest::Updates
        );
    }

    #[test]
    fn updates_text_wraps_inside_modal_card_at_1280_and_900() {
        for (w, h) in [(1280.0f32, 800.0f32), (900.0, 600.0)] {
            let mut s = crate::demo_state();
            demo_scene(&mut s);
            let mut r = rt_at(s, w, h);
            r.frame(0.0);
            for _ in 0..8 {
                r.frame(1.0 / 60.0);
            }
            let card = r
                .elements()
                .into_iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some("settings-modal-card"))
                .map(|e| e.rect)
                .expect("settings modal card");
            for key in [
                "updates-available-summary",
                "updates-footnote",
                "updates-runtime-note",
            ] {
                let e = r
                    .elements()
                    .into_iter()
                    .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                    .unwrap_or_else(|| panic!("{key} mounted at {w}x{h}"));
                assert!(e.wrap, "{key} wraps at {w}x{h}");
                assert!(
                    e.rect[0] >= card[0] - 1.0 && e.rect[0] + e.rect[2] <= card[0] + card[2] + 1.0,
                    "{key} stays within the modal card width at {w}x{h}: {:?} vs {:?}",
                    e.rect,
                    card
                );
            }
        }
    }

    #[test]
    fn updates_version_row_no_overlap_at_900_and_1280() {
        for (w, h) in [(900.0f32, 600.0f32), (1280.0, 800.0)] {
            let mut s = crate::demo_state();
            demo_scene(&mut s);
            let mut r = rt_at(s, w, h);
            r.frame(0.0);
            for _ in 0..8 {
                r.frame(1.0 / 60.0);
            }
            let card = r
                .elements()
                .into_iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some("settings-modal-card"))
                .map(|e| e.rect)
                .expect("settings modal card");
            let version = r
                .elements()
                .into_iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some("updates-version"))
                .map(|e| e.rect)
                .expect("updates version");
            let button = r
                .elements()
                .into_iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some("updates-check-btn"))
                .map(|e| e.rect)
                .expect("updates check button");
            let overlaps = version[0] < button[0] + button[2]
                && button[0] < version[0] + version[2]
                && version[1] < button[1] + button[3]
                && button[1] < version[1] + version[3];
            assert!(
                !overlaps,
                "version {version:?} and check button {button:?} overlap at {w}x{h}"
            );
            for (name, rect) in [("updates-version", version), ("updates-check-btn", button)] {
                assert!(
                    rect[0] >= card[0] - 1.0
                        && rect[1] >= card[1] - 1.0
                        && rect[0] + rect[2] <= card[0] + card[2] + 1.0
                        && rect[1] + rect[3] <= card[1] + card[3] + 1.0,
                    "{name} stays inside the modal card at {w}x{h}: {rect:?} vs {card:?}"
                );
            }
        }
    }

    #[test]
    fn update_popup_shows_over_chat_and_details_opens_updates_section() {
        let mut s = crate::demo_state();
        demo_popup_scene(&mut s);
        let mut r = rt_with(s);
        r.frame(0.0);
        for _ in 0..4 {
            r.frame(1.0 / 60.0);
        }
        assert!(r.find("update-popup").is_some(), "popup mounted");
        let preview = r
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("update-popup-whatsnew"));
        assert!(preview.is_some());
        tap(&mut r, "update-popup-details");
        assert!(r.state.settings_open, "details opens Settings");
        assert_eq!(
            settings_page::selected_dest(&r.state),
            settings_page::RailDest::Updates,
            "Settings opens on Updates"
        );
        assert!(!r.state.updates.popup_open);
        for _ in 0..4 {
            r.frame(1.0 / 60.0);
        }
        assert!(r.find("updates-page").is_some(), "Updates pane mounted");
        assert!(r.find("settings-modal-card").is_some());
        assert!(
            r.find("update-popup").is_none(),
            "popup suppressed under Settings"
        );
    }

    #[test]
    fn update_popup_install_closes_popup_and_opens_settings_on_updates() {
        let mut s = crate::demo_state();
        demo_popup_scene(&mut s);
        let mut r = rt_with(s);
        r.frame(0.0);
        for _ in 0..4 {
            r.frame(1.0 / 60.0);
        }
        assert!(r.find("update-popup").is_some());
        tap(&mut r, "update-popup-install");
        assert!(
            r.state.settings_open,
            "Install update opens Settings on Updates"
        );
        assert_eq!(
            settings_page::selected_dest(&r.state),
            settings_page::RailDest::Updates
        );
        assert!(!r.state.updates.popup_open, "popup closed");
        assert!(
            r.state.updates.status_error,
            "headless start_install reports unavailable and keeps Updates open"
        );
        for _ in 0..4 {
            r.frame(1.0 / 60.0);
        }
        assert!(r.find("updates-page").is_some(), "Updates pane mounted");
    }

    #[test]
    fn update_popup_escape_dismisses_for_session_without_persisting() {
        let mut s = crate::demo_state();
        demo_popup_scene(&mut s);
        let mut r = rt_with(s);
        r.frame(0.0);
        for _ in 0..4 {
            r.frame(1.0 / 60.0);
        }
        assert!(r.find("update-popup").is_some(), "popup mounted");
        r.update(|s, _| s.draft.focused = true);
        r.frame(1.0 / 60.0);
        r.key(rune::KeyEvent {
            key: crate::Key::Escape,
            mods: rune::Mods::default(),
        });
        for _ in 0..4 {
            r.frame(1.0 / 60.0);
        }
        assert!(!r.state.updates.popup_open, "Escape closes the popup");
        assert!(
            r.state.updates.dismissed_version.is_none(),
            "session-only Escape does not persist a dismissed version"
        );
        assert_eq!(
            r.state.updates.popup_seen.as_deref(),
            Some("0.2.0"),
            "still remembered for this session"
        );
        assert!(r.find("update-popup").is_none(), "popup unmounted");
    }

    #[test]
    fn update_popup_outside_press_dismisses_for_session_without_persisting() {
        let mut s = crate::demo_state();
        demo_popup_scene(&mut s);
        let mut r = rt_with(s);
        r.frame(0.0);
        for _ in 0..4 {
            r.frame(1.0 / 60.0);
        }
        assert!(r.find("update-popup").is_some(), "popup mounted");
        // Empty header strip well left of the top-right popup card.
        r.pointer_down(500.0, 28.0);
        r.pointer_up(500.0, 28.0);
        for _ in 0..4 {
            r.frame(1.0 / 60.0);
        }
        assert!(!r.state.updates.popup_open, "outside press closes popup");
        assert!(
            r.state.updates.dismissed_version.is_none(),
            "outside press does not persist a dismissed version"
        );
        assert!(r.find("update-popup").is_none(), "popup unmounted");
    }

    #[test]
    fn update_popup_escape_defers_to_open_header_menu_first() {
        let mut s = crate::demo_state();
        demo_popup_scene(&mut s);
        let mut r = rt_with(s);
        r.frame(0.0);
        for _ in 0..4 {
            r.frame(1.0 / 60.0);
        }
        r.update(|s, _| {
            s.draft.focused = true;
            s.expanded.insert(crate::HEADER_MENU_KEY.to_string());
        });
        r.frame(1.0 / 60.0);
        r.key(rune::KeyEvent {
            key: crate::Key::Escape,
            mods: rune::Mods::default(),
        });
        r.frame(1.0 / 60.0);
        assert!(
            !r.state.expanded.contains(crate::HEADER_MENU_KEY),
            "first Escape closes the header menu"
        );
        assert!(
            r.state.updates.popup_open,
            "update popup stays open while the menu closes"
        );
        r.key(rune::KeyEvent {
            key: crate::Key::Escape,
            mods: rune::Mods::default(),
        });
        r.frame(1.0 / 60.0);
        assert!(!r.state.updates.popup_open, "second Escape closes popup");
        assert!(r.state.updates.dismissed_version.is_none());
    }

    #[test]
    fn update_popup_later_dismisses_for_version() {
        let mut s = crate::demo_state();
        demo_popup_scene(&mut s);
        let mut r = rt_with(s);
        r.frame(0.0);
        for _ in 0..4 {
            r.frame(1.0 / 60.0);
        }
        tap(&mut r, "update-popup-close");
        assert!(!r.state.updates.popup_open);
        assert_eq!(r.state.updates.dismissed_version.as_deref(), Some("0.2.0"));
        assert!(r.find("update-popup").is_none(), "popup unmounted");
    }

    #[test]
    fn popup_hidden_under_settings_and_any_modal_or_onboarding() {
        // Settings on Updates with a popup state still mounted: hidden.
        let mut s = crate::demo_state();
        demo_popup_scene(&mut s);
        settings_page::open_at(&mut s, settings_page::RailDest::Updates);
        s.updates.popup_open = true;
        let mut r = rt_with(s);
        r.frame(0.0);
        for _ in 0..4 {
            r.frame(1.0 / 60.0);
        }
        assert!(
            r.find("update-popup").is_none(),
            "suppressed under Settings on Updates"
        );
        assert!(r.find("updates-page").is_some());

        // Settings open on a non-Update section: hidden too.
        let mut s2 = crate::demo_state();
        demo_popup_scene(&mut s2);
        s2.settings_open = true;
        s2.updates.popup_open = true;
        let mut r2 = rt_with(s2);
        r2.frame(0.0);
        for _ in 0..4 {
            r2.frame(1.0 / 60.0);
        }
        assert!(
            r2.find("update-popup").is_none(),
            "suppressed under the Settings modal"
        );

        // Any form modal / wot-admin / face editor / onboarding hides it.
        for (label, mutate) in [
            ("mcp form", 0),
            ("job create", 1),
            ("secrets form", 2),
            ("wot admin", 3),
            ("face editor", 4),
            ("onboarding", 5),
        ] {
            let mut s3 = crate::demo_state();
            demo_popup_scene(&mut s3);
            match mutate {
                0 => s3.mcp.show_form = true,
                1 => s3.jobs.show_create = true,
                2 => s3.secrets_admin.show_form = true,
                3 => s3.wot_admin.open = true,
                4 => s3.face_editor.open = true,
                _ => crate::onboarding::open(&mut s3),
            }
            let mut r3 = rt_with(s3);
            r3.frame(0.0);
            for _ in 0..4 {
                r3.frame(1.0 / 60.0);
            }
            assert!(
                r3.find("update-popup").is_none(),
                "popup suppressed under {label}"
            );
        }
    }

    #[test]
    fn desktop_json_dismissed_update_roundtrip_preserves_keys() {
        let tmp = std::env::temp_dir().join(format!(
            "wot-desktop-update-test-{}.json",
            std::process::id()
        ));
        let _ = std::fs::write(&tmp, r#"{"window_theme":"dark"}"#);
        crate::save_desktop_string_at(&tmp, "dismissed_update", Some("9.9.9")).unwrap();
        assert_eq!(
            crate::load_desktop_string_at(&tmp, "dismissed_update").as_deref(),
            Some("9.9.9")
        );
        let raw = std::fs::read_to_string(&tmp).unwrap();
        assert!(
            raw.contains("\"window_theme\": \"dark\""),
            "other keys kept"
        );
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn install_requires_newer_release_and_no_busy_phase() {
        let mut s = crate::demo_state();
        // No release yet: press is a no-op.
        start_install(&mut s);
        assert_eq!(s.updates.phase, Phase::Idle);
        // Headless (no waker): an offered release reports the limitation
        // instead of spawning a thread or changing into a busy phase.
        s.updates.release = Some(demo_release());
        s.updates.phase = Phase::Available;
        start_install(&mut s);
        assert_eq!(s.updates.phase, Phase::Available);
        assert!(s.updates.status_error);
        assert!(!s.updates.relaunch_pending);
        // Busy phase refuses a second start.
        s.updates.phase = Phase::Downloading;
        start_install(&mut s);
        assert_eq!(s.updates.phase, Phase::Downloading);
    }
}
