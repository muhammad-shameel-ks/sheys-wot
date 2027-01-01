#![cfg(unix)]
//! End-to-end tests for installed-agent providers: the real `wotd` binary, started the way a
//! desktop app starts it (bare `PATH`), driving fake `claude` / `opencode` / `omp` executables
//! that only the user's login shell knows about.
//!
//! `cargo test -p wot-daemon --test agents -- --ignored` runs the same conversation against the
//! CLIs really installed on this machine (uses their sign-in; a few small requests).

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use wot_client::Client;
use wot_core::settings::{ModelProvider, SettingsStore};
use wot_protocol::*;

/// Wants two tool calls in two steps, then answers with what they returned, so a turn only
/// succeeds when tools, results and call ids survive the round trip.
const DECIDE: &str = r#"
case "$input" in
  *"and again"*) step=again ;;
  *mango*) step=done ;;
  *pineapple*) step=two ;;
  *) step=one ;;
esac
"#;

const CLAUDE: &str = r#"#!/bin/sh
log() { printf '%s\n' "$*" >> "$HOME/claude.log"; }
case "$*" in
  --version) echo "9.9.1 (Claude Code)"; exit ;;
  "auth status --json")
    [ -e "$HOME/signed-out" ] && { echo '{"loggedIn":false}'; exit 1; }
    echo '{"loggedIn":true,"subscriptionType":"max"}'; exit ;;
esac
log "start $*"
echo $$ > "$HOME/claude.pid"
ev() { printf '{"type":"stream_event","event":%s}\n' "$1"; }
mcp() { printf '{"type":"control_request","request_id":"%s","request":{"subtype":"mcp_message","server_name":"wot","message":%s}}\n' "$1" "$2"; }
call() {
  ev '{"type":"message_start","message":{"usage":{"input_tokens":10}}}'
  ev '{"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"toolu_'$1'","name":"mcp__wot__bash","input":{}}}'
  ev '{"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{\"command\":\"cat '$1'.txt\"}"}}'
  ev '{"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":2}}'
  ev '{"type":"message_stop"}'
  mcp "$1" '{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"bash","arguments":{},"_meta":{"claudecode/toolUseId":"toolu_'$1'"}}}'
}
say() {
  ev '{"type":"message_start","message":{"usage":{"input_tokens":10}}}'
  ev '{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"claude "}}'
  ev '{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"'"$1"'"}}'
  ev '{"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":2}}'
  ev '{"type":"message_stop"}'
  echo '{"type":"result","num_turns":3,"is_error":false,"usage":{"input_tokens":99999,"output_tokens":2}}'
}
input=""
while read -r line; do
  case "$line" in
    *list_models*)
      log probe
      echo '{"type":"control_response","response":{"subtype":"success","request_id":"1","response":{"models":[{"value":"sonnet","displayName":"Sonnet 9","supportsEffort":true,"supportedEffortLevels":["low","high"]}]}}}'
      exit ;;
    *'"subtype":"initialize"'*)
      echo '{"type":"control_response","response":{"subtype":"success","request_id":"wot-init","response":{}}}'
      mcp list '{"jsonrpc":"2.0","id":1,"method":"tools/list"}'
      continue ;;
    *'"request_id":"list"'*)
      case "$line" in *'"name":"bash"'*) status=connected ;; *) status=failed ;; esac
      echo '{"type":"system","subtype":"init","tools":["mcp__wot__bash"],"mcp_servers":[{"name":"wot","status":"'$status'"}]}'
      continue ;;
  esac
  input="$input$line"
  case "$line" in
    *'"shouldQuery":false'*) echo '{"type":"result","num_turns":0,"is_error":false}'; continue ;;
    *'"type":"assistant"'*) continue ;;
    *"never answer"*) continue ;;
  esac
  @DECIDE@
  log "step $step"
  case $step in
    one | two) call $step ;;
    done) say "read pineapple and mango" ;;
    again) say "remembers" ;;
  esac
done
log stopped
"#;

const OPENCODE: &str = r#"#!/bin/sh
log() { printf '%s\n' "$*" >> "$HOME/opencode.log"; }
case "$*" in
  --version) echo "opencode v9.9.2"; exit ;;
  "auth list"*) echo '[{"id":"acme","connections":[{"id":"c"}]}]'; exit ;;
  "models --standalone")
    [ -n "$OPENCODE_CONFIG" ] || exit 9
    echo acme/fast; echo acme/plain; exit ;;
  "api GET /api/model")
    echo '{"data":[{"id":"fast","providerID":"acme","name":"Acme Fast","limit":{"context":5000},"variants":[{"id":"low"},{"id":"high"}]},{"id":"hidden","providerID":"acme","name":"Not runnable here"}]}'
    exit ;;
  serve*)
    [ -e "$HOME/serve.url" ] || { echo "Unknown command serve"; exit 1; }
    log serve
    printf '{"url":"%s"}\n' "$(cat "$HOME/serve.url")"
    cat > /dev/null
    log "serve stopped"; exit ;;
  "run --help") echo "  --archived   Create the session archived"; exit ;;
esac
log "$*"
input=$(cat)
case "$*" in
  *plain#*) echo '{"type":"error","error":{"type":"provider.no-route","message":"Variant unavailable for acme/plain: high"}}'; exit ;;
esac
@DECIDE@
say() { printf '{"type":"text","part":{"text":"%s"}}\n' "$1"; }
case $step in
  one) say '{\"tool_calls\":[{\"name\":\"bash\",\"arguments\":{\"command\":\"cat one.txt\"}}]}' ;;
  two) say '{\"tool_calls\":[{\"name\":\"bash\",\"arguments\":{\"command\":\"cat two.txt\"}}]}' ;;
  done) say '{\"reply\":\"opencode read pineapple and mango\"}' ;;
  again) say '{\"reply\":\"opencode remembers\"}' ;;
esac
echo '{"type":"step_finish","part":{"tokens":{"input":10,"output":2}}}'
"#;

const OMP: &str = r#"#!/bin/sh
log() { printf '%s\n' "$*" >> "$HOME/omp.log"; }
case "$*" in
  --version) echo "omp/9.9.3"; exit ;;
  "models --json") echo '{"models":[{"selector":"acme/omp-1","kind":"chat","name":"Omp One","thinking":["low","high"],"contextWindow":9000}]}'; exit ;;
esac
log "$*"
input=$(cat)
@DECIDE@
say() { printf '{"type":"message_end","message":{"role":"assistant","stopReason":"stop","content":[{"type":"text","text":"%s"}],"usage":{"input":10,"output":2}}}\n' "$1"; }
case $step in
  one) say '{\"tool_calls\":[{\"name\":\"bash\",\"arguments\":{\"command\":\"cat one.txt\"}}]}' ;;
  two) say '{\"tool_calls\":[{\"name\":\"bash\",\"arguments\":{\"command\":\"cat two.txt\"}}]}' ;;
  done) say '{\"reply\":\"omp read pineapple and mango\"}' ;;
esac
"#;

/// What `opencode serve` answers on, run by the test itself so it can look inside.
#[derive(Default)]
struct OpenCodeServer {
    /// `METHOD /path` and prompt texts, in order.
    seen: Mutex<Vec<String>>,
    /// Session id → everything it was told, and its model.
    sessions: Mutex<HashMap<String, (String, String)>>,
    listeners: Mutex<Vec<mpsc::Sender<String>>>,
}

impl OpenCodeServer {
    /// Make the fake `opencode` of `d` offer this server.
    fn install(d: &Wotd) -> Arc<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::fs::write(d.root.join("serve.url"), url).unwrap();
        let me = Arc::new(Self::default());
        let server = me.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let server = server.clone();
                std::thread::spawn(move || server.connection(stream));
            }
        });
        me
    }

    fn seen(&self, start: &str) -> Vec<String> {
        let seen = self.seen.lock().unwrap();
        seen.iter()
            .filter(|l| l.starts_with(start))
            .cloned()
            .collect()
    }

    fn connection(&self, mut stream: TcpStream) -> Option<()> {
        let mut input = BufReader::new(stream.try_clone().ok()?);
        loop {
            let (mut request, mut length, mut signed_in) = (String::new(), 0, false);
            input.read_line(&mut request).ok().filter(|n| *n > 0)?;
            loop {
                let mut header = String::new();
                input.read_line(&mut header).ok()?;
                let header = header.trim().to_ascii_lowercase();
                if header.is_empty() {
                    break;
                }
                if let Some(n) = header.strip_prefix("content-length:") {
                    length = n.trim().parse().ok()?;
                }
                signed_in |= header.starts_with("authorization: basic");
            }
            let mut body = vec![0; length];
            input.read_exact(&mut body).ok()?;
            let body = String::from_utf8(body).ok()?;
            let line = request.rsplit_once(' ')?.0.to_owned();
            if signed_in && line == "GET /api/event" {
                let (tx, rx) = mpsc::channel();
                self.listeners.lock().unwrap().push(tx);
                let head = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n";
                stream.write_all(head.as_bytes()).ok()?;
                stream
                    .write_all(b"data: {\"type\":\"server.connected\",\"data\":{}}\n\n")
                    .ok()?;
                for event in rx {
                    stream
                        .write_all(format!("data: {event}\n\n").as_bytes())
                        .ok()?;
                }
                return None;
            }
            let (status, reply) = match signed_in {
                false => ("401 Unauthorized", String::new()),
                true => ("200 OK", self.answer(&line, &body)),
            };
            let head = format!(
                "HTTP/1.1 {status}\r\ncontent-length: {}\r\n\r\n",
                reply.len()
            );
            stream.write_all((head + &reply).as_bytes()).ok()?;
        }
    }

    fn answer(&self, line: &str, body: &str) -> String {
        self.seen.lock().unwrap().push(line.to_owned());
        if line == "POST /api/session" {
            let mut sessions = self.sessions.lock().unwrap();
            let id = format!("ses_{}", sessions.len());
            sessions.insert(id.clone(), (String::new(), body.to_owned()));
            return format!(r#"{{"data":{{"id":"{id}"}}}}"#);
        }
        let mut path = line.split('/').skip(3);
        if let (Some(id), Some("prompt")) = (path.next(), path.next()) {
            self.seen.lock().unwrap().push(format!("told {body}"));
            let mut sessions = self.sessions.lock().unwrap();
            let (told, model) = sessions.get_mut(id).unwrap();
            told.push_str(body);
            let events = Self::turn(id, told, model);
            for tx in self.listeners.lock().unwrap().iter() {
                for event in &events {
                    let _ = tx.send(event.clone());
                }
            }
        }
        "{}".to_owned()
    }

    fn turn(id: &str, told: &str, model: &str) -> Vec<String> {
        let event = |kind: &str, rest: &str| {
            format!(r#"{{"type":"session.{kind}","data":{{"sessionID":"{id}"{rest}}}}}"#)
        };
        if model.contains("plain") && model.contains("variant") {
            let why = r#","error":{"type":"provider.no-route","message":"Variant unavailable for acme/plain: high"}"#;
            return vec![event("execution.failed", why)];
        }
        let bash = |file: &str| {
            format!(
                r#"{{"reply":"","tool_calls":[{{"name":"bash","arguments":{{"command":"cat {file}"}}}}]}}"#
            )
        };
        let raw = if told.contains("and again") {
            r#"{"reply":"opencode remembers"}"#.to_owned()
        } else if told.contains("mango") {
            r#"{"reply":"opencode read pineapple and mango"}"#.to_owned()
        } else if told.contains("pineapple") {
            bash("two.txt")
        } else {
            bash("one.txt")
        };
        // Another session's events come over the same stream.
        let mut events = vec![r#"{"type":"session.text.delta","data":{"sessionID":"ses_x","delta":"{\"reply\":\"not mine\"}"}}"#.to_owned()];
        for piece in raw.as_bytes().chunks(5) {
            let piece = std::str::from_utf8(piece).unwrap().replace('"', "\\\"");
            events.push(event("text.delta", &format!(r#","delta":"{piece}""#)));
        }
        events.push(event("step.ended", r#","tokens":{"input":10,"output":2}"#));
        events.push(event("execution.succeeded", ""));
        events
    }
}

fn executable(path: &Path, body: &str) {
    std::fs::write(path, body.replace("@DECIDE@", DECIDE)).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

struct Wotd {
    child: Child,
    root: PathBuf,
}

impl Drop for Wotd {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Wotd {
    /// A machine where the fakes are installed in a directory only the login shell adds.
    fn with_fakes() -> Self {
        let root = Self::root();
        let bin = root.join("tools");
        std::fs::create_dir_all(&bin).unwrap();
        executable(&bin.join("claude"), CLAUDE);
        executable(&bin.join("opencode"), OPENCODE);
        executable(&bin.join("omp"), OMP);
        let shell = root.join("shell");
        executable(
            &shell,
            &format!(
                "#!/bin/sh\necho 'rc file noise'\nPATH='{}':$PATH\nexport PATH\neval \"$2\"\n",
                bin.display()
            ),
        );
        let home = root.clone();
        Self::spawn(root, &home, &shell)
    }

    fn root() -> PathBuf {
        // Unix socket paths are limited to ~100 bytes: keep it short.
        let tail: String = TurnId::new().0.chars().rev().take(8).collect();
        let root = std::env::temp_dir().join(format!("wa-{tail}"));
        std::fs::create_dir_all(root.join("ws")).unwrap();
        std::fs::write(root.join("ws/one.txt"), "pineapple").unwrap();
        std::fs::write(root.join("ws/two.txt"), "mango").unwrap();
        root
    }

    fn spawn(root: PathBuf, home: &Path, shell: &Path) -> Self {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_wotd"));
        cmd.env_clear()
            .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
            .env("HOME", home)
            .env("SHELL", shell)
            .env("TMPDIR", std::env::temp_dir())
            .env("WOT_CONFIG_DIR", root.join("cfg"))
            .env("WOT_DATA_DIR", root.join("data"))
            .env("WOT_SOCKET", root.join("d.sock"))
            .env("WOT_WEB", "off")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        // Lets Claude Code find its sign-in in the macOS keychain (live test).
        if let Some(user) = std::env::var_os("USER") {
            cmd.env("USER", user);
        }
        let settings = SettingsStore::at(root.join("cfg"));
        settings.set_passive_learning(false).unwrap();
        Self {
            child: cmd.spawn().unwrap(),
            root,
        }
    }

    fn settings(&self) -> SettingsStore {
        SettingsStore::at(self.root.join("cfg"))
    }

    fn log(&self, agent: &str) -> String {
        std::fs::read_to_string(self.root.join(format!("{agent}.log"))).unwrap_or_default()
    }

    async fn connect(&self) -> Client {
        for _ in 0..200 {
            if let Ok(c) = Client::connect(&self.root.join("d.sock"), "test").await {
                return c;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("wotd did not start");
    }
}

async fn providers(c: &mut Client, refresh: bool) -> Vec<ProviderInfo> {
    match c.request(Op::ListProviders { refresh }).await.unwrap() {
        ServerMessage::Providers { providers, .. } => providers,
        other => panic!("{other:?}"),
    }
}

async fn provider(c: &mut Client, refresh: bool, id: &str) -> ProviderInfo {
    let all = providers(c, refresh).await;
    all.into_iter().find(|p| p.id == id).unwrap()
}

fn on(provider: &str, model: Option<&str>, effort: Option<EffortChoice>) -> TurnOptions {
    TurnOptions {
        provider: Some(provider.into()),
        models: model.map(str::to_owned).into_iter().collect(),
        effort,
        ..Default::default()
    }
}

async fn new_session(d: &Wotd, c: &mut Client) -> SessionId {
    let made = c
        .request(Op::CreateSession {
            bot: BotId("default".into()),
            workspace: Some(d.root.join("ws").to_string_lossy().into()),
        })
        .await
        .unwrap();
    let ServerMessage::SessionCreated { session, .. } = made else {
        panic!("{made:?}")
    };
    c.request(Op::Subscribe {
        session: session.clone(),
        since_seq: None,
    })
    .await
    .unwrap();
    session
}

#[derive(Default)]
struct Answer {
    /// Text as it arrived.
    parts: Vec<String>,
    calls: Vec<String>,
    input_tokens: Vec<u64>,
    error: Option<String>,
}

async fn send(
    c: &mut Client,
    session: &SessionId,
    text: &str,
    options: TurnOptions,
    wait: Duration,
) -> Answer {
    let mut a = Answer::default();
    let sent = c
        .request(Op::SendMessage {
            session: session.clone(),
            text: text.into(),
            idempotency_key: TurnId::new().0,
            options,
            attachments: Vec::new(),
        })
        .await;
    if let Err(e) = sent {
        a.error = Some(e.to_string());
        return a;
    }
    loop {
        let msg = tokio::time::timeout(wait, c.recv())
            .await
            .expect("the turn did not finish")
            .unwrap();
        let ServerMessage::Delta { event, .. } = msg else {
            continue;
        };
        match event {
            SessionEvent::AssistantTextDelta { text, .. } => a.parts.push(text),
            SessionEvent::ToolCallStarted { call, .. } => a.calls.push(call.0),
            SessionEvent::Usage { spend, .. } => a.input_tokens.push(spend.input_tokens),
            SessionEvent::TurnCompleted { .. } => return a,
            SessionEvent::TurnFailed { message, .. } => {
                a.error = Some(message);
                return a;
            }
            SessionEvent::ApprovalRequested { .. } => panic!("unexpected approval"),
            _ => {}
        }
    }
}

/// One user message in a fresh session: the reply, the tool call ids, and the turn's error.
async fn ask(
    d: &Wotd,
    c: &mut Client,
    text: &str,
    options: TurnOptions,
    wait: Duration,
) -> (String, Vec<String>, Option<String>) {
    let session = new_session(d, c).await;
    let a = send(c, &session, text, options, wait).await;
    (a.parts.concat(), a.calls, a.error)
}

const SOON: Duration = Duration::from_secs(30);

#[tokio::test]
async fn a_bare_path_daemon_finds_agents_through_the_login_shell() {
    let d = Wotd::with_fakes();
    let mut c = d.connect().await;
    let all = providers(&mut c, false).await;
    let row = |id: &str| all.iter().find(|p| p.id == id).unwrap();

    let claude = row("claude-code");
    assert!(claude.ready && claude.enabled, "{claude:?}");
    assert_eq!(claude.version.as_deref(), Some("9.9.1"));
    assert_eq!(claude.detail, "Claude Max Subscription");
    assert_eq!(claude.models[0].efforts, ["low", "high"]);
    assert!(claude.path.as_deref().unwrap().ends_with("tools/claude"));

    // Only runnable models, enriched with what the service knows about them.
    let opencode = row("opencode");
    let ids: Vec<&str> = opencode.models.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["acme/fast", "acme/plain"]);
    assert_eq!(
        opencode.models[0].display_name.as_deref(),
        Some("Acme Fast")
    );
    assert_eq!(opencode.models[0].efforts, ["low", "high"]);
    assert_eq!(opencode.models[0].context, Some(5000));

    let omp = row("omp");
    assert_eq!((omp.status.as_str(), omp.ready), ("available", true));
    assert_eq!(omp.models[0].id, "acme/omp-1");

    assert!(row("api").selected && !claude.selected);
}

#[tokio::test]
async fn every_agent_completes_a_turn_with_tools() {
    let d = Wotd::with_fakes();
    let high = Some(EffortChoice::High);
    for (id, model, reply) in [
        ("claude-code", "sonnet", "claude read pineapple and mango"),
        ("opencode", "acme/fast", "opencode read pineapple and mango"),
        ("omp", "acme/omp-1", "omp read pineapple and mango"),
    ] {
        let mut c = d.connect().await;
        // Longer than one argument may be on Linux (128 KiB).
        let text = format!("read both files {}", "x".repeat(200_000));
        let (got, calls, error) = ask(&d, &mut c, &text, on(id, Some(model), high), SOON).await;
        assert_eq!(error, None, "{id}");
        assert_eq!(got, reply);
        assert_eq!(calls.len(), 2, "{id}: {calls:?}");
        assert_ne!(calls[0], calls[1], "{id}: call ids repeat across steps");
    }
    assert!(d.log("claude").contains("--effort high"));
    let opencode = d.log("opencode");
    assert!(opencode.contains("acme/fast#high") && opencode.contains("--archived"));
    assert!(d.log("omp").contains("--thinking high"));
}

/// Poll for something the daemon does in the background.
async fn eventually(what: &str, done: impl Fn() -> bool) {
    for _ in 0..200 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("never happened: {what}");
}

#[tokio::test]
async fn claude_stays_open_across_steps_and_messages() {
    let d = Wotd::with_fakes();
    let mut c = d.connect().await;
    let session = new_session(&d, &mut c).await;
    let sonnet = || on("claude-code", Some("sonnet"), None);
    let a = send(&mut c, &session, "read both files", sonnet(), SOON).await;
    assert_eq!(a.error, None);
    assert_eq!(a.parts.concat(), "claude read pineapple and mango");
    assert_eq!(a.calls, ["toolu_one", "toolu_two"]);
    // Each step's own prompt size, not the sum the CLI reports at the end of its turn.
    assert_eq!(a.input_tokens, [10, 10, 10]);

    let a = send(&mut c, &session, "and again", sonnet(), SOON).await;
    assert_eq!(a.parts.concat(), "claude remembers");
    let log = d.log("claude");
    assert_eq!(log.matches("start ").count(), 1, "{log}");
    assert_eq!(log.matches("step ").count(), 4, "{log}");

    // Another model starts over, from the whole history.
    let opus = on("claude-code", Some("opus"), None);
    let a = send(&mut c, &session, "hello", opus, SOON).await;
    assert_eq!(a.error, None);
    assert_eq!(a.parts.concat(), "claude remembers");
    assert_eq!(d.log("claude").matches("start ").count(), 2);
}

#[tokio::test]
async fn stopping_a_turn_ends_the_cli() {
    let d = Wotd::with_fakes();
    let mut c = d.connect().await;
    let session = new_session(&d, &mut c).await;
    c.request(Op::SendMessage {
        session: session.clone(),
        text: "never answer".into(),
        idempotency_key: TurnId::new().0,
        options: on("claude-code", Some("sonnet"), None),
        attachments: Vec::new(),
    })
    .await
    .unwrap();
    let pid = d.root.join("claude.pid");
    eventually("claude starts", || {
        std::fs::read_to_string(&pid).is_ok_and(|p| p.ends_with('\n'))
    })
    .await;
    let pid = std::fs::read_to_string(&pid).unwrap();
    c.request(Op::Cancel { session }).await.unwrap();
    eventually("claude is gone", || {
        let alive = Command::new("/bin/kill")
            .args(["-0", pid.trim()])
            .stderr(Stdio::null())
            .status();
        !alive.unwrap().success()
    })
    .await;
}

#[tokio::test]
async fn opencode_shares_one_server_and_sends_only_what_is_new() {
    let d = Wotd::with_fakes();
    let server = OpenCodeServer::install(&d);
    let mut c = d.connect().await;
    let session = new_session(&d, &mut c).await;
    let fast = || on("opencode", Some("acme/fast"), Some(EffortChoice::High));
    let text = format!("read both files {}", "x".repeat(200_000));
    let a = send(&mut c, &session, &text, fast(), SOON).await;
    assert_eq!(a.error, None);
    assert_eq!(a.parts.concat(), "opencode read pineapple and mango");
    assert_eq!(a.calls.len(), 2);
    let a = send(&mut c, &session, "and again", fast(), SOON).await;
    assert_eq!(a.parts.concat(), "opencode remembers");

    // One session, archived from the start, told each thing once.
    assert_eq!(server.seen("POST /api/session").len(), 1 + 4);
    assert_eq!(server.seen("PATCH /api/session/ses_0").len(), 1);
    assert_eq!(server.seen("PUT ").len(), 1);
    let told = server.seen("told ");
    assert_eq!(told.len(), 4);
    assert!(told[0].len() > 200_000 && told[1..].iter().all(|t| t.len() < 1000));
    assert!(told[1].contains("pineapple") && told[2].contains("mango"));

    // A second chat uses the same server; an effort the model lacks falls back.
    let plain = on("opencode", Some("acme/plain"), Some(EffortChoice::High));
    let (reply, _, error) = ask(&d, &mut c, "read both files", plain, SOON).await;
    assert_eq!(
        (reply.as_str(), error),
        ("opencode read pineapple and mango", None)
    );
    eventually("the failed session is deleted", || {
        server.seen("DELETE /api/session/ses_1").len() == 1
    })
    .await;
    let log = d.log("opencode");
    assert_eq!(log.matches("serve\n").count(), 1, "{log}");
    assert!(!log.contains("run --standalone"), "{log}");
}

#[tokio::test]
async fn a_stopping_daemon_deletes_its_opencode_sessions() {
    let mut d = Wotd::with_fakes();
    let server = OpenCodeServer::install(&d);
    let mut c = d.connect().await;
    let options = on("opencode", Some("acme/fast"), None);
    let (_, _, error) = ask(&d, &mut c, "read both files", options, SOON).await;
    assert_eq!(error, None);
    assert!(server.seen("DELETE ").is_empty());
    let pid = d.child.id().to_string();
    let term = Command::new("/bin/kill").arg(pid).status();
    assert!(term.unwrap().success());
    assert!(d.child.wait().unwrap().success());
    assert_eq!(server.seen("DELETE ").len(), 1);
}

#[tokio::test]
async fn the_opencode_server_dies_with_the_daemon() {
    let mut d = Wotd::with_fakes();
    let _server = OpenCodeServer::install(&d);
    let mut c = d.connect().await;
    let options = on("opencode", Some("acme/fast"), None);
    let (_, _, error) = ask(&d, &mut c, "read both files", options, SOON).await;
    assert_eq!(error, None);
    assert!(!d.log("opencode").contains("serve stopped"));
    // SIGKILL: no chance to clean up.
    d.child.kill().unwrap();
    eventually("the server stops", || {
        d.log("opencode").contains("serve stopped")
    })
    .await;
}

#[tokio::test]
async fn an_effort_the_model_lacks_falls_back_to_its_default() {
    let d = Wotd::with_fakes();
    let mut c = d.connect().await;
    let options = on("opencode", Some("acme/plain"), Some(EffortChoice::High));
    let (reply, _, error) = ask(&d, &mut c, "read both files", options, SOON).await;
    assert_eq!(error, None);
    assert_eq!(reply, "opencode read pineapple and mango");
}

#[tokio::test]
async fn the_saved_default_agent_answers_without_overrides() {
    let d = Wotd::with_fakes();
    let s = d.settings();
    s.set_provider(ModelProvider::Omp).unwrap();
    s.set_cli_model(ModelProvider::Omp, "acme/omp-1").unwrap();
    let mut c = d.connect().await;
    let (reply, _, error) = ask(&d, &mut c, "read both files", TurnOptions::default(), SOON).await;
    assert_eq!(
        (reply.as_str(), error),
        ("omp read pineapple and mango", None)
    );
    assert!(provider(&mut c, false, "omp").await.selected);
    let listed = c.request(Op::ListModels).await.unwrap();
    let ServerMessage::Models { models, .. } = listed else {
        panic!("{listed:?}")
    };
    assert_eq!(models[0].id, "acme/omp-1");
}

#[tokio::test]
async fn turned_off_agents_are_not_started_and_say_so() {
    let d = Wotd::with_fakes();
    d.settings()
        .set_agent_enabled(ModelProvider::ClaudeCode, false)
        .unwrap();
    let mut c = d.connect().await;
    let row = provider(&mut c, false, "claude-code").await;
    assert_eq!(row.status, "disabled");
    assert!(row.installed && !row.enabled && !row.ready);
    let (_, _, error) = ask(&d, &mut c, "hi", on("claude-code", None, None), SOON).await;
    assert!(error.unwrap().contains("turned off"));
    assert_eq!(d.log("claude"), "", "a disabled agent was started");

    // Turning it on applies without a restart or a rescan.
    d.settings()
        .set_agent_enabled(ModelProvider::ClaudeCode, true)
        .unwrap();
    assert!(provider(&mut c, false, "claude-code").await.ready);
}

#[tokio::test]
async fn discovery_is_cached_until_a_rescan() {
    let d = Wotd::with_fakes();
    let mut c = d.connect().await;
    let probes = || d.log("claude").matches("probe").count();
    providers(&mut c, false).await;
    providers(&mut c, false).await;
    assert_eq!(probes(), 1);

    // Signed out, and a CLI installed meanwhile: a rescan sees both.
    std::fs::write(d.root.join("signed-out"), "").unwrap();
    assert!(provider(&mut c, false, "claude-code").await.ready);
    let row = provider(&mut c, true, "claude-code").await;
    assert_eq!((row.status.as_str(), row.ready), ("signed_out", false));
    assert_eq!(probes(), 2);
}

#[tokio::test]
async fn a_wrong_custom_path_is_reported_and_a_right_one_used() {
    let d = Wotd::with_fakes();
    let custom = d.root.join("my-omp");
    d.settings()
        .set_agent_path(ModelProvider::Omp, Some(&custom.to_string_lossy()))
        .unwrap();
    let mut c = d.connect().await;
    assert_eq!(provider(&mut c, false, "omp").await.status, "not_installed");
    let (_, _, error) = ask(&d, &mut c, "hi", on("omp", None, None), SOON).await;
    assert!(error.unwrap().contains("my-omp"));

    executable(&custom, OMP);
    let row = provider(&mut c, true, "omp").await;
    assert_eq!(row.path.as_deref(), Some(&*custom.to_string_lossy()));
    let (reply, _, error) = ask(&d, &mut c, "go", on("omp", None, None), SOON).await;
    assert_eq!(
        (reply.as_str(), error),
        ("omp read pineapple and mango", None)
    );
}

/// `WOT_LIVE_AGENTS="opencode=provider/model claude-code=haiku"` picks other agents/models.
#[tokio::test]
#[ignore = "uses the agent CLIs installed and signed in on this machine"]
async fn live_installed_agents_complete_a_turn_with_tools() {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap());
    let shell = PathBuf::from(std::env::var_os("SHELL").unwrap());
    let d = Wotd::spawn(Wotd::root(), &home, &shell);
    let mut c = d.connect().await;
    let all = providers(&mut c, false).await;
    let wanted = std::env::var("WOT_LIVE_AGENTS").unwrap_or_else(|_| "claude-code=haiku".into());
    for pick in wanted.split_whitespace() {
        let (id, model) = pick.split_once('=').expect("agent=model");
        let row = all.iter().find(|p| p.id == id).unwrap();
        assert!(row.ready, "{id}: {} {}", row.status, row.detail);
        assert!(
            row.models.iter().any(|m| m.id == model),
            "{id} lists {model}"
        );
        let text = "Use the bash tool twice, one call per step: first `cat one.txt`, then, \
                    after seeing its output, `cat two.txt`. Then reply with both words.";
        let options = on(id, Some(model), Some(EffortChoice::Low));
        let session = new_session(&d, &mut c).await;
        let start = std::time::Instant::now();
        let a = send(&mut c, &session, text, options.clone(), SOON * 4).await;
        let first = start.elapsed();
        assert_eq!(a.error, None, "{pick}");
        let (reply, calls) = (a.parts.concat().to_lowercase(), a.calls);
        assert!(
            reply.contains("pineapple") && reply.contains("mango"),
            "{pick}: {reply}"
        );
        let start = std::time::Instant::now();
        let text = "Without tools: which of the two words did you read first? Answer in a \
                    paragraph of about 80 words about that fruit.";
        let b = send(&mut c, &session, text, options, SOON * 4).await;
        let second = start.elapsed();
        assert_eq!(b.error, None, "{pick}");
        assert!(
            b.parts.concat().to_lowercase().contains("pineapple"),
            "{pick}: {:?}",
            b.parts
        );
        let unique: std::collections::HashSet<_> = calls.iter().collect();
        assert_eq!(unique.len(), calls.len(), "{pick}: {calls:?}");
        println!(
            "{pick}: {} models, {} calls in {first:.1?}, follow-up in {second:.1?} ({} parts), input tokens {:?} {:?}",
            row.models.len(),
            calls.len(),
            b.parts.len(),
            a.input_tokens,
            b.input_tokens
        );
    }
}
