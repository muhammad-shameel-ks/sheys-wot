//! Closing a terminal's processes: hang up the shell's terminal, wait briefly, then kill the
//! process groups that remain. Signals go to process groups, never to program names.

use std::time::{Duration, Instant};

use super::{HANGUP_WAIT, KILL_WAIT, Terminal};

impl Terminal {
    /// Process groups currently attached to this terminal's PTY slave device.
    #[cfg(unix)]
    fn tty_groups(&self) -> Vec<i32> {
        let Some(tty) = &self.tty else {
            return Vec::new();
        };
        let tty = tty.strip_prefix("/dev/").unwrap_or(tty);
        let output = std::process::Command::new("ps")
            .args(["-axo", "pgid=,tty="])
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output();
        let mut groups = Vec::new();
        if let Ok(output) = output {
            for line in String::from_utf8_lossy(&output.stdout).lines() {
                let mut fields = line.split_whitespace();
                let (Some(pgid), Some(device)) = (fields.next(), fields.next()) else {
                    continue;
                };
                if device == tty
                    && let Ok(pgid) = pgid.parse::<i32>()
                    && pgid > 0
                    && !groups.contains(&pgid)
                {
                    groups.push(pgid);
                }
            }
        }
        groups
    }

    #[cfg(unix)]
    fn process_groups(&self) -> Vec<i32> {
        let mut groups: Vec<i32> = Vec::new();
        let mut push = |pgid: i32| {
            if pgid > 0 && !groups.contains(&pgid) {
                groups.push(pgid);
            }
        };
        if let Some(pid) = self.pid.and_then(|pid| i32::try_from(pid).ok()) {
            push(pid);
        }
        if let Ok(master) = self.master.lock()
            && let Some(master) = master.as_ref()
            && let Some(foreground) = master.process_group_leader()
        {
            push(foreground);
        }
        // Interactive shells put each background job in its own process group. Find every
        // group attached to this PTY by device, never by program name.
        for pgid in self.tty_groups() {
            push(pgid);
        }
        groups
    }

    #[cfg(unix)]
    fn signal_groups(&self, signal: &str, groups: &[i32]) {
        for &pgid in groups {
            // Signals go to the whole process group (`-pgid`), never to a process name.
            let _ = std::process::Command::new("kill")
                .arg(format!("-{signal}"))
                .arg("--")
                .arg(format!("-{pgid}"))
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
        }
    }

    #[cfg(unix)]
    pub(super) fn hangup(&self) {
        let groups = self.process_groups();
        self.signal_groups("HUP", &groups);
    }

    #[cfg(not(unix))]
    pub(super) fn hangup(&self) {
        if let Some(pid) = self.pid {
            let pid = pid.to_string();
            let _ = std::process::Command::new("taskkill")
                .args(["/T", "/PID", &pid])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
        }
    }

    #[cfg(unix)]
    pub(super) fn kill(&self) {
        let groups = self.process_groups();
        self.signal_groups("KILL", &groups);
        self.kill_child();
    }

    #[cfg(not(unix))]
    pub(super) fn kill(&self) {
        if let Some(pid) = self.pid {
            let pid = pid.to_string();
            let _ = std::process::Command::new("taskkill")
                .args(["/T", "/F", "/PID", &pid])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
        }
        self.kill_child();
    }

    fn kill_child(&self) {
        let mut killer = self.killer.lock().unwrap_or_else(|e| e.into_inner());
        let _ = killer.kill();
    }

    /// Hang up the whole terminal group, wait briefly, then kill whatever is left.
    #[cfg(unix)]
    pub(super) fn terminate_blocking(&self) {
        if self.has_ended() {
            return;
        }
        // Capture the groups before hangup: when the shell exits, background jobs lose the
        // controlling terminal and can no longer be found by device.
        let groups = self.process_groups();
        self.signal_groups("HUP", &groups);
        let start = Instant::now();
        if self.wait_ended(HANGUP_WAIT) {
            // The shell is gone; jobs that ignored hangup may still be alive.
            let mut leftover: Vec<i32> = groups.into_iter().filter(|g| group_alive(*g)).collect();
            if leftover.is_empty() {
                return;
            }
            while Instant::now().duration_since(start) < HANGUP_WAIT
                && leftover.iter().any(|g| group_alive(*g))
            {
                std::thread::sleep(Duration::from_millis(10));
            }
            leftover.retain(|g| group_alive(*g));
            if !leftover.is_empty() {
                self.signal_groups("KILL", &leftover);
                self.kill_child();
                wait_groups_gone(&leftover, KILL_WAIT);
            }
            return;
        }
        // The shell itself is still alive after the hangup wait: kill every group.
        let mut all = groups;
        for pgid in self.process_groups() {
            if !all.contains(&pgid) {
                all.push(pgid);
            }
        }
        let alive: Vec<i32> = all.into_iter().filter(|g| group_alive(*g)).collect();
        self.signal_groups("KILL", &alive);
        self.kill_child();
        wait_groups_gone(&alive, KILL_WAIT);
        let _ = self.wait_ended(KILL_WAIT);
    }

    #[cfg(not(unix))]
    pub(super) fn terminate_blocking(&self) {
        if self.has_ended() {
            return;
        }
        self.hangup();
        if self.wait_ended(HANGUP_WAIT) {
            return;
        }
        self.kill();
        let _ = self.wait_ended(KILL_WAIT);
    }
}

#[cfg(unix)]
fn group_alive(pgid: i32) -> bool {
    std::process::Command::new("kill")
        .args(["-0", "--", &format!("-{pgid}")])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

#[cfg(unix)]
fn wait_groups_gone(groups: &[i32], timeout: Duration) {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline && groups.iter().any(|g| group_alive(*g)) {
        std::thread::sleep(Duration::from_millis(10));
    }
}
