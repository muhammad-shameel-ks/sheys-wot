//! The line over an empty new chat. A built-in set fits the time of day; the daemon adds the
//! user's name (from memory, never the account's) and lines it wrote from what the wots
//! remember. Each new chat shows another one.
use crate::*;
use rune::LocalTime;

pub(crate) const PLAIN: &str = "What can I help you with?";
const NAME: &str = "{name}";
/// How often the daemon is asked again, at most.
const ASK_EVERY_S: f64 = 3600.0;

pub(crate) struct Hello {
    pub line: String,
    name: Option<String>,
    lines: Vec<String>,
    turn: usize,
    asked_t: Option<f64>,
    /// Asked, no answer yet: an older daemon answers with an error that is nobody's business.
    waiting: bool,
}

impl Default for Hello {
    fn default() -> Self {
        Self {
            line: PLAIN.into(),
            name: None,
            lines: Vec::new(),
            turn: 0,
            asked_t: None,
            waiting: false,
        }
    }
}

const ANYTIME: [&str; 16] = [
    PLAIN,
    "What are we doing today?",
    "What's on your mind?",
    "Where should we start?",
    "What would you like to get done?",
    "Got something for me?",
    "What can I take off your plate?",
    "Ask me anything.",
    "Ready when you are.",
    "What are you working on?",
    "Big idea or small fix?",
    "What should we figure out?",
    "Let's make something.",
    "What's next?",
    "Start anywhere.",
    "A blank page. My favourite.",
];
const ANYTIME_NAMED: [&str; 12] = [
    "Hi {name}. What can I help you with?",
    "Hi {name}, what are we doing?",
    "Hey {name}. Where should we start?",
    "What's on your mind, {name}?",
    "Good to see you, {name}.",
    "Ready when you are, {name}.",
    "{name}, what's next?",
    "Hello {name}. Got something for me?",
    "What are we making, {name}?",
    "Hey {name}. What's the plan?",
    "Back at it, {name}?",
    "What can I take off your plate, {name}?",
];

fn by_hour(hour: u32, named: bool) -> &'static [&'static str] {
    match (hour, named) {
        (5..=11, true) => &[
            "Good morning, {name}.",
            "Morning, {name}. What's first?",
            "Morning, {name}. Coffee, then what?",
        ],
        (5..=11, false) => &["Good morning. What's first?", "Morning. Where do we start?"],
        (12..=16, true) => &[
            "Good afternoon, {name}.",
            "Afternoon, {name}. What's up?",
            "How's the day going, {name}?",
        ],
        (12..=16, false) => &["Good afternoon. What's up?", "How's the day going?"],
        (17..=21, true) => &[
            "Good evening, {name}.",
            "Evening, {name}. What are we doing?",
            "Evening, {name}. One more thing?",
        ],
        (17..=21, false) => &["Good evening. What's up?", "Evening. One more thing?"],
        (_, true) => &[
            "Hi {name}. Quiet hours, good ideas.",
            "Still up, {name}? Me too.",
        ],
        (_, false) => &["Quiet hours, good ideas.", "Still up? Me too."],
    }
}

/// The `turn`-th line. Written lines take every other turn when there are any.
fn pick(name: Option<&str>, lines: &[String], turn: usize, hour: u32) -> String {
    let fill = |t: &str| t.replace(NAME, name.unwrap_or_default());
    let usable: Vec<&String> = lines
        .iter()
        .filter(|l| name.is_some() || !l.contains(NAME))
        .collect();
    let mut nth = turn;
    if !usable.is_empty() {
        nth = turn / 2;
        if turn.is_multiple_of(2) {
            return fill(usable[nth % usable.len()]);
        }
    }
    let named = name.is_some();
    let mut pool: Vec<&str> = by_hour(hour, named).to_vec();
    // Knowing the name doesn't mean saying it every time.
    if named {
        pool.extend(ANYTIME_NAMED);
    }
    pool.extend(ANYTIME);
    // A stride that shares no factor with the length visits every line before repeating.
    let n = pool.len();
    let stride = [7, 11, 13]
        .into_iter()
        .find(|k| !n.is_multiple_of(*k))
        .unwrap_or(1);
    fill(pool[nth.wrapping_mul(stride) % n])
}

/// Snapshots and tests keep the plain line.
fn fixed() -> bool {
    cfg!(test) || rune::is_headless()
}

fn refresh(s: &mut State) {
    if fixed() {
        return;
    }
    let h = &mut s.hello;
    let hour = LocalTime::at(now_ms()).hour;
    h.line = pick(h.name.as_deref(), &h.lines, h.turn, hour);
}

/// A new chat opens: another line.
pub(crate) fn next(s: &mut State) {
    let h = &mut s.hello;
    h.turn = if h.turn == 0 {
        // Another start of the app, another place to start.
        (now_ms() / 1000 % 9973) as usize + 1
    } else {
        h.turn.wrapping_add(1)
    };
    refresh(s);
}

/// While an empty chat is open: ask the daemon, at most hourly.
pub(crate) fn tick(s: &mut State, t: f64) {
    if !s.connected
        || !matches!(s.sel, Sel::Draft)
        || s.hello.asked_t.is_some_and(|at| t - at < ASK_EVERY_S)
    {
        return;
    }
    s.hello.asked_t = Some(t);
    s.hello.waiting = send_op(s, serde_json::json!({ "type": "get_greetings" }));
}

/// The `greetings` reply.
pub(crate) fn apply(s: &mut State, msg: &serde_json::Value) -> bool {
    let first = s.hello.name.is_none() && s.hello.lines.is_empty();
    let name = get_str(msg, "name");
    s.hello.waiting = false;
    s.hello.name = (!name.trim().is_empty()).then(|| name.trim().to_string());
    s.hello.lines = get(msg, "lines")
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect();
    // Right after the start the line may still change; later it stays until the next chat.
    if first {
        refresh(s);
    }
    first
}

/// The error of a daemon from before this op.
pub(crate) fn swallow_error(s: &mut State, message: &str) -> bool {
    let ours = s.hello.waiting && message.contains("get_greetings");
    if ours {
        s.hello.waiting = false;
    }
    ours
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_vary_and_never_show_an_empty_name() {
        let made = vec![
            "Back to the garden, {name}?".to_string(),
            "Tea first?".into(),
        ];
        for hour in 0..24 {
            let mut seen = HashSet::new();
            for turn in 0..60 {
                let anon = pick(None, &made, turn, hour);
                assert!(!anon.contains(NAME) && !anon.contains("garden"), "{anon}");
                let named = pick(Some("Ada"), &made, turn, hour);
                assert!(!named.contains(NAME), "{named}");
                seen.insert(named);
            }
            assert!(seen.len() > 25, "{} lines at {hour}", seen.len());
        }
        assert_eq!(pick(Some("Ada"), &made, 0, 9), "Back to the garden, Ada?");
    }

    #[test]
    fn an_older_daemon_stays_quiet() {
        let mut s = demo_state();
        let err = serde_json::json!({ "type": "error", "code": "bad_request",
            "message": "invalid message: unknown variant `get_greetings`, expected one of …" });
        s.hello.waiting = true;
        apply_message(&mut s, &err);
        assert!(s.error_note.is_empty());
        apply_message(
            &mut s,
            &serde_json::json!({ "type": "greetings", "name": "Ada", "lines": ["Hi {name}"] }),
        );
        assert_eq!(s.hello.name.as_deref(), Some("Ada"));
        assert_eq!(s.hello.lines.len(), 1);
    }
}
