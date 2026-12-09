//! `wot sessions`: list sessions known to the daemon.

use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Result, bail};
use wot_protocol::{Op, ServerMessage, SessionStatus};

use crate::{daemon_ctl, ui};

/// "just now", "5m ago", "3h ago", "2d ago".
pub fn ago(now_ms: i64, then_ms: i64) -> String {
    let secs = ((now_ms - then_ms) / 1000).max(0);
    match secs {
        0..=59 => "just now".to_owned(),
        60..=3599 => format!("{}m ago", secs / 60),
        3600..=86399 => format!("{}h ago", secs / 3600),
        _ => format!("{}d ago", secs / 86400),
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn status_word(s: SessionStatus) -> String {
    match s {
        SessionStatus::Idle => ui::dim("idle"),
        SessionStatus::Running => ui::green("running"),
        SessionStatus::AwaitingApproval => ui::yellow("awaiting approval"),
        SessionStatus::Paused => ui::yellow("paused"),
    }
}

pub async fn sessions() -> Result<()> {
    let mut client = daemon_ctl::connect_or_start().await?;
    let ServerMessage::Sessions { sessions, .. } = client.request(Op::ListSessions).await? else {
        bail!("unexpected reply from the daemon");
    };
    if sessions.is_empty() {
        outln!("no sessions yet; try `wot run \"hello\"`");
        return Ok(());
    }
    let now = now_ms();
    for s in sessions {
        outln!(
            "{}  {}  {}  {}",
            s.id,
            ui::dim(&format!("{:<10}", ago(now, s.updated_at_ms))),
            status_word(s.status),
            match (s.kind.as_deref(), &s.title) {
                (Some("chat"), Some(t)) => format!("chat @{}: {t}", s.bot),
                (Some("chat"), None) => format!("chat @{}", s.bot),
                _ => ui::dim(s.workspace.as_deref().unwrap_or("-")),
            }
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_times() {
        let now = 10_000_000_000;
        assert_eq!(ago(now, now), "just now");
        assert_eq!(ago(now, now - 5 * 60_000), "5m ago");
        assert_eq!(ago(now, now - 3 * 3_600_000), "3h ago");
        assert_eq!(ago(now, now - 2 * 86_400_000), "2d ago");
        assert_eq!(
            ago(now, now + 5_000),
            "just now",
            "clock skew never goes negative"
        );
    }
}
