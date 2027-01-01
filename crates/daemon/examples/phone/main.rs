//! Stand-in for the mobile app, for trying a real tunnel:
//!
//! ```text
//! cargo run -p wot-daemon --example phone -- pair 'wot://pair?...' /tmp/phone.json
//! cargo run -p wot-daemon --example phone -- chat /tmp/phone.json "hello"
//! ```

mod client;

use std::path::Path;

use client::{AnyError, Phone};
use wot_protocol::{Op, ServerMessage, SessionEvent, TurnOptions};
use wot_remote::{KeyPair, PairingLink, decode_key, encode_key};

#[tokio::main]
async fn main() -> Result<(), AnyError> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["pair", link, state] => {
            let link: PairingLink = link.parse()?;
            let me = KeyPair::generate()?;
            let mut phone = Phone::connect(&link.url, &link.daemon, &me, Some(link.code)).await?;
            let saved = [
                link.url,
                encode_key(&link.daemon),
                encode_key(&me.private),
                encode_key(&me.public),
            ];
            let state = std::path::absolute(state)?;
            let dir = state.parent().unwrap_or(Path::new("/"));
            wot_core::vault::write_private(dir, &state, &serde_json::to_vec(&saved)?)?;
            println!("paired");
            println!("{:?}", phone.request(Op::ListBots).await?);
        }
        ["chat", state, text] => {
            let [url, daemon, private, public]: [String; 4] =
                serde_json::from_slice(&std::fs::read(state)?)?;
            let key = |s: &str| decode_key(s).ok_or("bad key in the state file");
            let me = KeyPair {
                private: key(&private)?,
                public: key(&public)?,
            };
            let mut phone = Phone::connect(&url, &key(&daemon)?, &me, None).await?;
            let started = phone
                .request(Op::StartChat {
                    bot: None,
                    text: text.into(),
                    idempotency_key: format!("phone-{}", std::process::id()),
                    options: TurnOptions::default(),
                    attachments: Vec::new(),
                })
                .await?;
            let ServerMessage::SessionCreated { session, .. } = started else {
                return Err(format!("{started:?}").into());
            };
            let since_seq = Some(0);
            phone.send(Op::Subscribe { session, since_seq }).await?;
            loop {
                if let ServerMessage::Delta { event, .. } = phone.recv().await? {
                    match event {
                        SessionEvent::AssistantTextDelta { text, .. } => print!("{text}"),
                        SessionEvent::TurnCompleted { .. } => break println!(),
                        SessionEvent::TurnFailed { .. } => return Err(format!("{event:?}").into()),
                        _ => {}
                    }
                }
            }
        }
        _ => println!("usage: phone pair <link> <state file> | phone chat <state file> <text>"),
    }
    Ok(())
}
