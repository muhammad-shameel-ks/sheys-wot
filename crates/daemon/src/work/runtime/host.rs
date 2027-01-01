//! What wots and coding agents can do in Work ([`WorkHost`]), and the tokens that say which
//! agent is calling.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};

use futures_util::future::BoxFuture;
use sha2::{Digest, Sha256};
use wot_core::work::store::AgentRow;
use wot_core::work::tools::{
    Caller, MAX_CHILDREN, MAX_DEPTH, MAX_RUNNING, Overview, StartRequest, WorkDoor, WorkHost,
};
use wot_protocol::{BotId, SessionId, TurnId, TurnOptions, WorkAgentInfo, WorkspaceInfo};

use super::{MAX_MESSAGE_BYTES, Start, laxness};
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

    /// The door wots and coding agents reach Work through.
    pub fn work_door(self: &Arc<Self>) -> Arc<dyn WorkDoor> {
        Arc::new(Host(Arc::downgrade(self)))
    }
}

impl WorkDoor for Host {
    fn caller_for_token(&self, token: &str) -> Option<Caller> {
        self.daemon().ok()?.caller_for_token(token)
    }
}

struct Host(Weak<Daemon>);

impl Host {
    fn daemon(&self) -> Result<Arc<Daemon>, String> {
        self.0
            .upgrade()
            .ok_or_else(|| "the daemon is shutting down".into())
    }
}

/// An agent the caller started itself: nothing else is theirs to read or steer.
fn child(d: &Daemon, caller: &Caller, agent: &SessionId) -> Result<AgentRow, String> {
    d.journal
        .store()
        .work_agent(agent)
        .map_err(|e| e.to_string())?
        .filter(|a| !a.archived && !a.native && a.parent.as_ref() == Some(&caller.session))
        .ok_or_else(|| format!("you started no coding agent with the id {agent}"))
}

fn running_limit(d: &Daemon) -> Result<(), String> {
    match d.work_running() {
        n if n >= MAX_RUNNING => Err(format!(
            "{n} coding agents are working already (the limit is {MAX_RUNNING}); wait for one to \
             finish"
        )),
        _ => Ok(()),
    }
}

fn project_of(d: &Daemon, caller: &Caller, name: Option<&str>) -> Result<String, String> {
    let store = d.journal.store();
    let projects = store.projects().map_err(|e| e.to_string())?;
    let found = match name {
        Some(name) => {
            let path = std::path::Path::new(name).canonicalize().ok();
            projects
                .iter()
                .find(|p| p.id == name)
                .or_else(|| {
                    projects
                        .iter()
                        .find(|p| path.as_deref() == Some(std::path::Path::new(&p.path)))
                })
                .or_else(|| {
                    let mut named = projects.iter().filter(|p| p.name == name);
                    named.next().filter(|_| named.next().is_none())
                })
                .map(|p| p.id.clone())
        }
        None => match &caller.workspace {
            Some(w) => store
                .workspace(w)
                .map_err(|e| e.to_string())?
                .map(|w| w.project),
            None => None,
        },
    };
    found.ok_or_else(|| {
        let known: Vec<String> = projects
            .iter()
            .map(|p| format!("{} ({})", p.name, p.path))
            .collect();
        format!(
            "name a project in Work by id, unique name or path; there are: {}",
            if known.is_empty() {
                "none yet (the user adds folders in Work)".into()
            } else {
                known.join(", ")
            }
        )
    })
}

impl WorkHost for Host {
    fn overview<'a>(&'a self, _caller: &'a Caller) -> BoxFuture<'a, Result<Overview, String>> {
        Box::pin(async move {
            let d = self.daemon()?;
            let drivers = d.work_drivers();
            let providers = match drivers.providers() {
                Some(p) => p,
                None => d
                    .list_providers(false)
                    .await
                    .into_iter()
                    .filter(|p| p.installed && p.enabled && drivers.adapter(&p.id).is_some())
                    .map(|p| (p.id, p.models.into_iter().map(|m| m.id).collect()))
                    .collect(),
            };
            let store = d.journal.store();
            let err = |e: wot_core::store::StoreError| e.to_string();
            Ok(Overview {
                projects: store.projects().map_err(err)?,
                workspaces: store.workspaces().map_err(err)?,
                agents: store
                    .work_agents()
                    .map_err(err)?
                    .iter()
                    .map(AgentRow::info)
                    .collect(),
                providers,
            })
        })
    }

    fn start<'a>(
        &'a self,
        caller: &'a Caller,
        request: StartRequest,
    ) -> BoxFuture<'a, Result<(WorkspaceInfo, WorkAgentInfo), String>> {
        Box::pin(async move {
            let d = self.daemon()?;
            let _one = d.work.structure.lock().await;
            if caller.depth >= MAX_DEPTH {
                return Err(format!(
                    "agents can start agents only {MAX_DEPTH} deep; do this yourself"
                ));
            }
            if laxness(request.agent.mode) > laxness(caller.mode) {
                return Err("an agent cannot be started in a laxer mode than your own".into());
            }
            // A model naming local files to send along could hand them anywhere.
            if !request.agent.attachments.is_empty() {
                return Err("attachments cannot be passed on; name the files in the text".into());
            }
            let children = d
                .journal
                .store()
                .work_agents()
                .map_err(|e| e.to_string())?
                .iter()
                .filter(|a| !a.native && a.parent.as_ref() == Some(&caller.session))
                .count();
            if children >= MAX_CHILDREN {
                return Err(format!(
                    "you have {children} coding agents already (the limit is {MAX_CHILDREN}); \
                     reuse one by sending it a message"
                ));
            }
            running_limit(&d)?;
            let project = project_of(&d, caller, request.project.as_deref())?;
            let (workspace, agent) = d
                .start_work(Start {
                    project,
                    placement: request.placement,
                    title: None,
                    agent: Some(request.agent),
                    key: format!("work-host:{}", TurnId::new()),
                    parent: Some(caller.session.clone()),
                })
                .await
                .map_err(|e| e.message)?;
            let agent = agent.ok_or("no agent was started")?;
            Ok((workspace, agent))
        })
    }

    fn read<'a>(
        &'a self,
        caller: &'a Caller,
        agent: &'a SessionId,
    ) -> BoxFuture<'a, Result<(WorkAgentInfo, String), String>> {
        Box::pin(async move {
            let d = self.daemon()?;
            let row = child(&d, caller, agent)?;
            let last = d
                .journal
                .store()
                .final_assistant_message(agent)
                .map_err(|e| e.to_string())?
                .unwrap_or_default();
            Ok((row.info(), last))
        })
    }

    fn send<'a>(
        &'a self,
        caller: &'a Caller,
        agent: &'a SessionId,
        text: String,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let d = self.daemon()?;
            child(&d, caller, agent)?;
            if text.trim().is_empty() || text.len() > MAX_MESSAGE_BYTES {
                return Err("the message is empty or too large".into());
            }
            if !d.work_is_running(agent) {
                running_limit(&d)?;
            }
            d.work_message(
                agent,
                text,
                format!("work-host:{}", TurnId::new()),
                TurnOptions::default(),
                Vec::new(),
                false,
                true,
            )
            .map(drop)
            .map_err(|e| e.message)
        })
    }

    fn stop<'a>(
        &'a self,
        caller: &'a Caller,
        agent: &'a SessionId,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let d = self.daemon()?;
            child(&d, caller, agent)?;
            d.work_cancel(agent).map_err(|e| e.message)
        })
    }
}
