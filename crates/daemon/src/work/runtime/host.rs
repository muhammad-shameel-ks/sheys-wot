//! What wots and coding agents can do in Work ([`WorkHost`]), and the tokens that say which
//! agent is calling.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};

use futures_util::future::BoxFuture;
use sha2::{Digest, Sha256};
use wot_core::work::tools::{Caller, Overview, StartRequest, WorkHost};
use wot_protocol::{BotId, SessionId, WorkAgentInfo, WorkspaceInfo};

use crate::Daemon;

/// Hashes of the tokens of running agent processes. Memory only.
#[derive(Default)]
pub struct Tokens(Mutex<HashMap<[u8; 32], SessionId>>);

fn hash(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}

impl Tokens {
    /// A new token for `session`; its earlier one stops working.
    pub fn issue(&self, session: &SessionId) -> String {
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes).expect("the system has randomness");
        let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        let mut map = self.0.lock().expect("tokens poisoned");
        map.retain(|_, s| s != session);
        map.insert(hash(&token), session.clone());
        token
    }

    pub fn revoke(&self, session: &SessionId) {
        self.0
            .lock()
            .expect("tokens poisoned")
            .retain(|_, s| s != session);
    }

    pub fn clear(&self) {
        self.0.lock().expect("tokens poisoned").clear();
    }

    fn session(&self, token: &str) -> Option<SessionId> {
        self.0
            .lock()
            .expect("tokens poisoned")
            .get(&hash(token))
            .cloned()
    }
}

impl Daemon {
    /// Who holds an agent's token; `None` for an unknown or revoked one.
    pub fn caller_for_token(&self, token: &str) -> Option<Caller> {
        let session = self.work.tokens.session(token)?;
        let store = self.journal.store();
        let agent = store.work_agent(&session).ok().flatten()?;
        let mut depth = 1;
        let mut parent = agent.parent.clone();
        // Bounded: a chat (no agent row) ends the chain.
        while let Some(p) = parent.filter(|_| depth < 16) {
            let Some(row) = store.work_agent(&p).ok().flatten() else {
                break;
            };
            depth += 1;
            parent = row.parent;
        }
        Some(Caller {
            bot: BotId(self.default_bot()),
            session,
            depth,
            workspace: Some(agent.workspace),
            mode: agent.mode,
        })
    }

    pub fn work_host(self: &Arc<Self>) -> Arc<dyn WorkHost> {
        Arc::new(Host(Arc::downgrade(self)))
    }
}

struct Host(Weak<Daemon>);

impl WorkHost for Host {
    fn overview<'a>(&'a self, _caller: &'a Caller) -> BoxFuture<'a, Result<Overview, String>> {
        Box::pin(async { Err("not built yet".into()) })
    }

    fn start<'a>(
        &'a self,
        _caller: &'a Caller,
        _request: StartRequest,
    ) -> BoxFuture<'a, Result<(WorkspaceInfo, WorkAgentInfo), String>> {
        Box::pin(async { Err("not built yet".into()) })
    }

    fn read<'a>(
        &'a self,
        _caller: &'a Caller,
        _agent: &'a SessionId,
    ) -> BoxFuture<'a, Result<(WorkAgentInfo, String), String>> {
        Box::pin(async { Err("not built yet".into()) })
    }

    fn send<'a>(
        &'a self,
        _caller: &'a Caller,
        _agent: &'a SessionId,
        _text: String,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async { Err("not built yet".into()) })
    }

    fn stop<'a>(
        &'a self,
        _caller: &'a Caller,
        _agent: &'a SessionId,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async { Err("not built yet".into()) })
    }
}
