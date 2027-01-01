//! OpenCode as a coding agent with its own tools.

use async_trait::async_trait;

use super::{Adapter, OpenSpec, Opened, WorkError};

#[derive(Default)]
pub struct OpenCode {}

#[async_trait]
impl Adapter for OpenCode {
    async fn open(&self, _spec: OpenSpec) -> Result<Opened, WorkError> {
        Err(WorkError::Unsupported(
            "OpenCode agents are not built yet".into(),
        ))
    }
}
