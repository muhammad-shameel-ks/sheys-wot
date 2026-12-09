//! Test support shared by this crate's tests and by the daemon's integration tests
//! (enabled with the `testing` feature). Not part of the public API surface.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use futures_util::future::BoxFuture;
use serde_json::Value;

use crate::llm::{ChatRequest, LlmBackend, LlmError, LlmEvent, LlmStream, TokenUsage};

pub use crate::tools::testutil::TempDir;

/// An `LlmBackend` that replays canned responses and records every request.
pub struct ScriptedLlm {
    pub scripts: Mutex<VecDeque<Result<Vec<LlmEvent>, LlmError>>>,
    pub requests: Mutex<Vec<ChatRequest>>,
}

impl ScriptedLlm {
    pub fn new(scripts: Vec<Result<Vec<LlmEvent>, LlmError>>) -> Arc<Self> {
        Arc::new(Self {
            scripts: Mutex::new(scripts.into()),
            requests: Mutex::new(Vec::new()),
        })
    }
    pub fn requests(&self) -> Vec<ChatRequest> {
        self.requests.lock().unwrap().clone()
    }
}

impl LlmBackend for ScriptedLlm {
    fn stream<'a>(
        &'a self,
        req: &'a ChatRequest,
        _: Option<&'a str>,
    ) -> BoxFuture<'a, Result<LlmStream, LlmError>> {
        Box::pin(async move {
            self.requests.lock().unwrap().push(req.clone());
            let next = self
                .scripts
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_else(|| Err(LlmError::Api("script exhausted".into())))?;
            let (tx, rx) = tokio::sync::mpsc::channel(next.len() + 1);
            for ev in next {
                tx.try_send(Ok(ev)).unwrap();
            }
            Ok(rx)
        })
    }
}

pub fn say(s: &str) -> Result<Vec<LlmEvent>, LlmError> {
    Ok(vec![
        LlmEvent::TextDelta(s.into()),
        LlmEvent::Usage(TokenUsage {
            input_tokens: 10,
            output_tokens: 2,
            cached_tokens: 0,
        }),
        LlmEvent::Finish("stop".into()),
    ])
}

pub fn call(id: &str, name: &str, args: Value) -> Result<Vec<LlmEvent>, LlmError> {
    Ok(vec![
        LlmEvent::ToolCallDelta {
            index: 0,
            id: Some(id.into()),
            name: Some(name.into()),
            arguments: Some(args.to_string()),
        },
        LlmEvent::Finish("tool_calls".into()),
    ])
}
