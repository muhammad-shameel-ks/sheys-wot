//! Claude Code as a coding agent with its own tools.

use async_trait::async_trait;

use super::{Adapter, OpenSpec, Opened, WorkError};

pub struct ClaudeCode;

#[async_trait]
impl Adapter for ClaudeCode {
    async fn open(&self, _spec: OpenSpec) -> Result<Opened, WorkError> {
        Err(WorkError::Unsupported(
            "Claude Code agents are not built yet".into(),
        ))
    }
}
