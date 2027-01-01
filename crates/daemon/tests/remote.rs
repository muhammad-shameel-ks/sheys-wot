#![cfg(unix)]
//! Remote access end to end: a real daemon and a phone speaking the encrypted protocol.

#[path = "../examples/phone/client.rs"]
mod client;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use client::{Phone, binary};
use futures_util::SinkExt;
use futures_util::future::BoxFuture;
use tokio_tungstenite::{connect_async, tungstenite::Message};
use wot_client::Client;
use wot_core::llm::{ChatRequest, LlmBackend, LlmError, LlmEvent, LlmStream};
use wot_core::settings::Settings;
use wot_core::testing::{ScriptedLlm, call, say};
use wot_core::{journal::Journal, memory::MemoryStore, store::Store};
use wot_daemon::{Daemon, LlmProvider, remote, server, socket};
use wot_protocol::*;
use wot_remote::{ClientHello, Initiator, KeyPair, PairingLink};

struct Env {
    daemon: Arc<Daemon>,
    /// A local client, i.e. the owner at the computer.
    local: Client,
    llm: Arc<ScriptedLlm>,
    dir: PathBuf,
}

impl Drop for Env {
    fn drop(&mut self) {
        self.daemon.shutdown();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Routes automatic-title requests away from the scripted chat responses, like a real provider.
struct MainOnly(Arc<ScriptedLlm>);

impl LlmBackend for MainOnly {
    fn stream<'a>(
        &'a self,
        req: &'a ChatRequest,
        session: Option<&'a str>,
    ) -> BoxFuture<'a, Result<LlmStream, LlmError>> {
        if wot_core::title::is_title_request(req) {
            Box::pin(async { Err(LlmError::Api("no title script".into())) })
        } else {
            Box::pin(async move { LlmBackend::stream(self.0.as_ref(), req, session).await })
        }
    }
}

struct MainOnlyProvider(Arc<MainOnly>);

impl LlmProvider for MainOnlyProvider {
    fn backend(&self) -> Result<Arc<dyn LlmBackend>, String> {
        Ok(self.0.clone())
    }
}

async fn boot(dir: &std::path::Path, llm: Arc<ScriptedLlm>) -> (Arc<Daemon>, Client) {
    let daemon = Daemon::new(
        Arc::new(Journal::new(Store::open_in_memory().unwrap())),
        Arc::new(MainOnlyProvider(Arc::new(MainOnly(llm)))),
        Settings::default,
        dir.join("bots"),
        Arc::new(MemoryStore::open_in_memory().unwrap()),
    );
    let path = dir.join(format!("{}.sock", dir.read_dir().unwrap().count()));
    tokio::spawn(server::serve(
        socket::bind(&path).await.unwrap(),
        daemon.clone(),
    ));
    let local = Client::connect(&path, "test").await.unwrap();
    (daemon, local)
}

async fn start() -> Env {
    start_with(vec![say("pong")]).await
}

async fn start_with(script: Vec<Result<Vec<LlmEvent>, LlmError>>) -> Env {
    let tail: String = TurnId::new().0.chars().rev().take(8).collect();
    let dir = std::env::temp_dir().join(format!("wr-{tail}"));
    std::fs::create_dir_all(&dir).unwrap();
    let llm = ScriptedLlm::new(script);
    let (daemon, local) = boot(&dir, llm.clone()).await;
    Env {
        daemon,
        local,
        llm,
        dir,
    }
}

impl Env {
    async fn remote(&mut self, op: Op) -> RemoteInfo {
        match self.local.request(op).await.unwrap() {
            ServerMessage::Remote { remote, .. } => remote,
            other => panic!("unexpected {other:?}"),
        }
    }

    /// Turn it on at a free port; returns the address a phone would reach it at.
    async fn on(&mut self) -> String {
        let info = self.remote(on(0)).await;
        assert!(info.enabled && info.listening);
        format!("ws://127.0.0.1:{}/remote", info.port)
    }

    async fn link(&mut self) -> PairingLink {
        match self
            .local
            .request(Op::PairDevice { request: None })
            .await
            .unwrap()
        {
            ServerMessage::Pairing { link, .. } => link.parse().unwrap(),
            other => panic!("unexpected {other:?}"),
        }
    }

    async fn paired(&mut self) -> (String, PairingLink, KeyPair, Phone) {
        let url = self.on().await;
        let link = self.link().await;
        let me = KeyPair::generate().unwrap();
        let phone = Phone::connect(&url, &link.daemon, &me, Some(link.code.clone()))
            .await
            .unwrap();
        (url, link, me, phone)
    }
}

fn on(port: u16) -> Op {
    Op::SetRemote {
        enabled: true,
        url: Some("wot.example.com".into()),
        port: Some(port),
    }
}

fn off() -> Op {
    Op::SetRemote {
        enabled: false,
        url: None,
        port: None,
    }
}

async fn refused(url: &str, link: &PairingLink, me: &KeyPair, code: Option<String>) {
    let e = Phone::connect(url, &link.daemon, me, code).await.err();
    let e = e.expect("must be refused").to_string();
    assert!(e.contains("4401"), "{e}");
}

/// The connection ends soon, whatever is still in flight.
async fn ends(phone: &mut Phone) {
    let drained = async { while phone.recv().await.is_ok() {} };
    tokio::time::timeout(Duration::from_secs(5), drained)
        .await
        .expect("still connected");
}

#[tokio::test]
async fn a_phone_pairs_chats_and_comes_back_without_a_code() {
    let mut env = start().await;
    let (url, link, me, mut phone) = env.paired().await;
    assert_eq!(link.url, "wss://wot.example.com/remote");

    let started = phone
        .request(Op::StartChat {
            bot: None,
            text: "ping".into(),
            idempotency_key: "k".into(),
            options: TurnOptions::default(),
            attachments: Vec::new(),
        })
        .await
        .unwrap();
    let ServerMessage::SessionCreated { session, .. } = started else {
        panic!("unexpected {started:?}");
    };
    let since_seq = Some(0);
    phone
        .send(Op::Subscribe { session, since_seq })
        .await
        .unwrap();
    let mut reply = String::new();
    loop {
        if let ServerMessage::Delta { event, .. } = phone.recv().await.unwrap() {
            match event {
                SessionEvent::AssistantTextDelta { text, .. } => reply += &text,
                SessionEvent::TurnCompleted { .. } => break,
                _ => {}
            }
        }
    }
    assert_eq!(reply, "pong");

    let devices = env.remote(Op::GetRemote).await.devices;
    assert_eq!(devices.len(), 1);
    assert_eq!(devices[0].name, "test phone");
    assert!(devices[0].connected && devices[0].last_seen_ms.is_some());

    drop(phone);
    Phone::connect(&url, &link.daemon, &me, None).await.unwrap();
    assert_eq!(env.remote(Op::GetRemote).await.devices.len(), 1);
}

#[tokio::test]
async fn a_paired_phone_can_pin_mark_unread_and_rename_a_chat() {
    let mut env = start().await;
    let (.., mut phone) = env.paired().await;
    let started = phone
        .request(Op::StartChat {
            bot: None,
            text: "ping".into(),
            idempotency_key: "k".into(),
            options: TurnOptions::default(),
            attachments: Vec::new(),
        })
        .await
        .unwrap();
    let ServerMessage::SessionCreated { session, .. } = started else {
        panic!("unexpected {started:?}");
    };
    for op in [
        Op::SetChatPinned {
            session: session.clone(),
            pinned: true,
        },
        Op::SetChatUnread {
            session: session.clone(),
            unread: true,
        },
        Op::RenameChat {
            session: session.clone(),
            title: Some("Phone title".into()),
        },
    ] {
        let reply = phone.request(op).await.unwrap();
        assert!(matches!(reply, ServerMessage::Ack { .. }), "{reply:?}");
    }
    let ServerMessage::Sessions { sessions, .. } =
        env.local.request(Op::ListSessions).await.unwrap()
    else {
        panic!("expected sessions");
    };
    let chat = sessions.iter().find(|x| x.id == session).unwrap();
    assert!(chat.pinned && chat.unread);
    assert_eq!(chat.title.as_deref(), Some("Phone title"));
}

#[tokio::test]
async fn messages_larger_than_one_record_pass_both_ways() {
    let mut env = start().await;
    let (.., mut phone) = env.paired().await;
    // Under the 64 KiB persona limit, but over one record once its newlines are escaped.
    let agents_md = "a\n".repeat(31_000);
    phone
        .request(Op::CreateBot {
            name: "ada".into(),
            agents_md: agents_md.clone(),
        })
        .await
        .unwrap();
    let ServerMessage::Bots { bots, .. } = phone.request(Op::ListBots).await.unwrap() else {
        panic!("expected bots");
    };
    assert!(bots.iter().any(|b| b.agents_md.trim() == agents_md.trim()));
}

#[tokio::test]
async fn it_is_off_by_default_and_pairing_needs_it_on() {
    let mut env = start().await;
    let info = env.remote(Op::GetRemote).await;
    assert!(!info.enabled && !info.listening);
    assert_eq!(info.port, 6769);
    assert!(
        env.local
            .request(Op::PairDevice { request: None })
            .await
            .is_err()
    );
    let no_url = Op::SetRemote {
        enabled: true,
        url: None,
        port: Some(0),
    };
    assert!(env.local.request(no_url).await.is_err());
}

#[tokio::test]
async fn strangers_and_used_or_replaced_codes_are_refused() {
    let mut env = start().await;
    let (url, link, ..) = env.paired().await;
    let stranger = KeyPair::generate().unwrap();
    refused(&url, &link, &stranger, None).await;
    refused(&url, &link, &stranger, Some("guess".into())).await;
    refused(&url, &link, &stranger, Some(link.code.clone())).await;

    let older = env.link().await;
    let newer = env.link().await;
    refused(&url, &older, &stranger, Some(older.code.clone())).await;
    Phone::connect(&url, &newer.daemon, &stranger, Some(newer.code))
        .await
        .unwrap();

    // Not our protocol at all.
    let (mut ws, _) = connect_async(&url).await.unwrap();
    ws.send(Message::Binary(b"junk".to_vec().into()))
        .await
        .unwrap();
    assert!(
        binary(&mut ws)
            .await
            .unwrap_err()
            .to_string()
            .contains("4401")
    );
    // Nor is the unauthenticated web UI reachable on this port.
    assert!(connect_async(url.replace("/remote", "/ws")).await.is_err());
    assert_eq!(env.remote(Op::GetRemote).await.devices.len(), 2);
}

#[tokio::test]
async fn a_recorded_connection_cannot_be_replayed() {
    let mut env = start().await;
    let url = env.on().await;
    let link = env.link().await;
    let me = KeyPair::generate().unwrap();
    // What a tunnel operator could have recorded: everything the phone sent.
    let hello = ClientHello {
        name: String::new(),
        code: Some(link.code.clone()),
    };
    let (init, first) = Initiator::start(&me, &link.daemon, &hello).unwrap();
    let (mut ws, _) = connect_async(&url).await.unwrap();
    ws.send(Message::Binary(first.clone().into()))
        .await
        .unwrap();
    let (mut sealer, _) = init.finish(&binary(&mut ws).await.unwrap()).unwrap();
    let op = br#"{"req_id":"1","op":{"type":"hello","client":"x","protocol_version":1}}"#;
    let second = sealer.seal(op).next().unwrap().unwrap();
    ws.send(Message::Binary(second.clone().into()))
        .await
        .unwrap();
    binary(&mut ws).await.unwrap();
    drop(ws);

    let (mut ws, _) = connect_async(&url).await.unwrap();
    for record in [first, second] {
        ws.send(Message::Binary(record.into())).await.unwrap();
    }
    let ended = async { while binary(&mut ws).await.is_ok() {} };
    tokio::time::timeout(Duration::from_secs(5), ended)
        .await
        .expect("a replay must be dropped");
}

#[tokio::test]
async fn phones_cannot_touch_secrets_servers_pairing_or_wipe() {
    let mut env = start().await;
    let (.., mut phone) = env.paired().await;
    let bot = BotId("default".into());
    let script = Op::CreateJob {
        bot: bot.clone(),
        name: "x".into(),
        kind: "script".into(),
        cron: "* * * * *".into(),
        task: String::new(),
        script: "true".into(),
        secrets: vec![],
    };
    let servers = Op::RefreshMcp {
        bot: bot.clone(),
        force: true,
    };
    let secret = Op::DeleteSecret {
        bot: bot.clone(),
        name: "K".into(),
        shared: false,
    };
    let delete = Op::DeleteBot { bot };
    for op in [
        Op::WipeAllData,
        Op::PairDevice { request: None },
        Op::CheckRemote,
        Op::GetRemote,
        off(),
        script,
        servers,
        secret,
        delete,
    ] {
        let reply = phone.request(op.clone()).await.unwrap();
        assert!(
            matches!(
                &reply,
                ServerMessage::Error {
                    code: ErrorCode::Unauthorized,
                    ..
                }
            ),
            "{op:?} -> {reply:?}"
        );
    }
    // And the connection is still good for what is allowed.
    let reply = phone.request(Op::ListSessions).await.unwrap();
    assert!(matches!(reply, ServerMessage::Sessions { .. }));
}

#[tokio::test]
async fn phones_cannot_name_local_paths_but_can_still_chat() {
    let mut env = start().await;
    let (.., mut phone) = env.paired().await;
    let with_file = |text: &str| Op::StartChat {
        bot: None,
        text: text.into(),
        idempotency_key: TurnId::new().0,
        options: TurnOptions::default(),
        attachments: vec![AttachmentInput {
            path: "/etc/hosts".into(),
        }],
    };
    let reply = phone.request(with_file("look")).await.unwrap();
    assert!(
        matches!(
            &reply,
            ServerMessage::Error {
                code: ErrorCode::Unauthorized,
                ..
            }
        ),
        "{reply:?}"
    );
    let send = Op::SendMessage {
        session: SessionId("s".into()),
        text: "x".into(),
        idempotency_key: "k".into(),
        options: TurnOptions::default(),
        attachments: vec![AttachmentInput {
            path: "/etc/hosts".into(),
        }],
    };
    let reply = phone.request(send).await.unwrap();
    assert!(
        matches!(
            &reply,
            ServerMessage::Error {
                code: ErrorCode::Unauthorized,
                ..
            }
        ),
        "{reply:?}"
    );
    let mut plain = with_file("hi");
    if let Op::StartChat { attachments, .. } = &mut plain {
        attachments.clear();
    }
    let reply = phone.request(plain).await.unwrap();
    assert!(
        matches!(reply, ServerMessage::SessionCreated { .. }),
        "{reply:?}"
    );
}

#[tokio::test]
async fn revoking_or_turning_it_off_disconnects_at_once() {
    let mut env = start().await;
    let (url, link, me, mut phone) = env.paired().await;
    let id = env.remote(Op::GetRemote).await.devices[0].id.clone();
    let left = env.remote(Op::RevokeDevice { id: id.clone() }).await;
    assert!(left.devices.is_empty());
    ends(&mut phone).await;
    refused(&url, &link, &me, None).await;
    assert!(env.local.request(Op::RevokeDevice { id }).await.is_err());

    let link = env.link().await;
    let mut phone = Phone::connect(&url, &link.daemon, &me, Some(link.code))
        .await
        .unwrap();
    let info = env.remote(off()).await;
    assert!(!info.enabled && !info.listening);
    assert_eq!(info.devices.len(), 1, "phones stay paired");
    ends(&mut phone).await;
    assert!(connect_async(&url).await.is_err(), "port is closed");
}

#[tokio::test]
async fn wiping_all_data_unpairs_every_phone() {
    let mut env = start().await;
    let (url, link, me, mut phone) = env.paired().await;
    env.local.request(Op::WipeAllData).await.unwrap();
    ends(&mut phone).await;
    refused(&url, &link, &me, None).await;
}

#[tokio::test]
async fn pairing_survives_a_restart_and_its_file_is_private() {
    use std::os::unix::fs::PermissionsExt;
    let mut env = start().await;
    let (_, link, me, phone) = env.paired().await;
    drop(phone);
    let file = env.dir.join("vault/remote.json");
    let mode = std::fs::metadata(file).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);

    env.daemon.shutdown();
    let (daemon, local) = boot(&env.dir, env.llm.clone()).await;
    (env.daemon, env.local) = (daemon, local);
    assert!(!env.remote(Op::GetRemote).await.listening);
    remote::start_saved(&env.daemon).await;
    let info = env.remote(Op::GetRemote).await;
    assert!(info.listening);
    let url = format!("ws://127.0.0.1:{}/remote", info.port);
    Phone::connect(&url, &link.daemon, &me, None).await.unwrap();
}

#[tokio::test]
async fn a_busy_port_changes_nothing() {
    let mut env = start().await;
    let (.., mut phone) = env.paired().await;
    let before = env.remote(Op::GetRemote).await;
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = taken.local_addr().unwrap().port();
    assert!(env.local.request(on(port)).await.is_err());
    assert_eq!(env.remote(Op::GetRemote).await, before);
    phone.request(Op::ListBots).await.unwrap();
}

/// Ask the default wot for a QR code; returns the chat once the wot has stopped talking.
async fn wot_pairs(env: &mut Env) -> (SessionId, PairingRequest) {
    let chat = chat(env, None).await;
    let snap = env.idle(&chat, 1).await;
    let request = snap.pending_pairing.expect("a pairing is open");
    (chat, request)
}

async fn chat(env: &mut Env, bot: Option<BotId>) -> SessionId {
    let start = Op::StartChat {
        bot,
        text: "connect my phone".into(),
        idempotency_key: TurnId::new().0,
        options: TurnOptions::default(),
        attachments: Vec::new(),
    };
    match env.local.request(start).await.unwrap() {
        ServerMessage::SessionCreated { session, .. } => session,
        other => panic!("unexpected {other:?}"),
    }
}

impl Env {
    fn snapshot(&self, chat: &SessionId) -> SessionSnapshot {
        self.daemon.journal().store().snapshot(chat).unwrap().0
    }

    /// Wait until the chat has `n` finished turns and nothing is running.
    async fn idle(&self, chat: &SessionId, n: usize) -> SessionSnapshot {
        for _ in 0..500 {
            let snap = self.snapshot(chat);
            let said = |r: Role| snap.messages.iter().filter(|m| m.role == r).count();
            if snap.status == SessionStatus::Idle && said(Role::Assistant) >= n {
                assert_eq!(said(Role::User), n);
                return snap;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("still busy: {:?}", self.snapshot(chat));
    }

    async fn link_for(&mut self, request: &str) -> Result<PairingLink, String> {
        let request = Some(request.to_owned());
        match self.local.request(Op::PairDevice { request }).await {
            Ok(ServerMessage::Pairing { link, .. }) => Ok(link.parse().unwrap()),
            Ok(other) => panic!("unexpected {other:?}"),
            Err(e) => Err(e.to_string()),
        }
    }
}

fn pair_call() -> Result<Vec<LlmEvent>, LlmError> {
    call("c1", "remote", serde_json::json!({"action": "pair"}))
}

#[tokio::test]
async fn a_wot_starts_pairing_and_hears_how_it_went_but_never_sees_the_code() {
    let script = vec![pair_call(), say("scan it"), say("try again"), say("done!")];
    let mut env = start_with(script).await;
    let url = env.on().await;
    let (chat, request) = wot_pairs(&mut env).await;
    let link = env.link_for(&request.id).await.unwrap();
    assert_eq!(env.link_for(&request.id).await.unwrap().code, link.code);
    assert!(env.link_for("other").await.is_err());

    // A wrong code is reported once, however often it is tried.
    let me = KeyPair::generate().unwrap();
    for _ in 0..3 {
        refused(&url, &link, &me, Some("stale".into())).await;
    }
    let snap = env.idle(&chat, 2).await;
    assert!(snap.messages[2].text.starts_with("[Phone pairing failed"));
    assert!(snap.pending_pairing.is_some(), "the code still works");

    Phone::connect(&url, &link.daemon, &me, Some(link.code.clone()))
        .await
        .unwrap();
    let snap = env.idle(&chat, 3).await;
    assert!(snap.messages[4].text.starts_with("[Phone pairing done"));
    assert!(snap.messages[4].text.contains("test phone"));
    assert!(snap.pending_pairing.is_none());
    assert_eq!(snap.notices.last().unwrap().title, "Paired with test phone");
    assert!(env.link_for(&request.id).await.is_err());

    let events = env.daemon.journal().store().events_since(&chat, 0).unwrap();
    assert!(!format!("{events:?}").contains(&link.code));
    assert!(!format!("{:?}", env.llm.requests()).contains(&link.code));
}

#[tokio::test]
async fn turning_it_off_closes_an_open_pairing() {
    let mut env = start_with(vec![pair_call(), say("scan it")]).await;
    env.on().await;
    let (chat, request) = wot_pairs(&mut env).await;
    env.remote(off()).await;
    let snap = env.snapshot(&chat);
    assert!(snap.pending_pairing.is_none());
    assert_eq!(
        snap.notices.last().unwrap().title,
        "Phone pairing cancelled"
    );
    assert!(env.link_for(&request.id).await.is_err());
}

#[tokio::test]
async fn only_the_default_wot_gets_the_tool() {
    let mut env = start().await;
    let ada = BotId("ada".into());
    let create = Op::CreateBot {
        name: ada.0.clone(),
        agents_md: "x".into(),
    };
    env.local.request(create).await.unwrap();
    for (bot, offered) in [(None, true), (Some(ada), false)] {
        env.llm.scripts.lock().unwrap().push_back(say("ok"));
        let chat = chat(&mut env, bot).await;
        env.idle(&chat, 1).await;
        let request = env.llm.requests().pop().unwrap();
        assert_eq!(request.tools.iter().any(|t| t.name == "remote"), offered);
    }
}

#[tokio::test]
async fn the_check_tells_this_daemon_from_anything_else() {
    async fn check(env: &mut Env) -> (bool, String) {
        match env.local.request(Op::CheckRemote).await.unwrap() {
            ServerMessage::RemoteCheck { ok, message, .. } => (ok, message),
            other => panic!("unexpected {other:?}"),
        }
    }
    let mut env = start().await;
    assert!(!check(&mut env).await.0, "off");
    let port = env.remote(on(0)).await.port;
    let at = |target: u16| Op::SetRemote {
        enabled: true,
        url: Some(format!("ws://127.0.0.1:{target}")),
        port: Some(port),
    };
    env.remote(at(port)).await;
    let (ok, message) = check(&mut env).await;
    assert!(ok, "{message}");

    // Another daemon answers there: not this one.
    let mut other = start().await;
    let elsewhere = other.remote(on(0)).await.port;
    env.remote(at(elsewhere)).await;
    assert!(!check(&mut env).await.0);
}
