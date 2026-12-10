//! One remote MCP tool, presented to the agent like any built-in tool.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use futures_util::future::BoxFuture;
use serde_json::Value;

use super::hub::{Hub, ToolDef};
use crate::llm::ToolSpec;
use crate::tools::{MAX_OUTPUT_BYTES, Risk, Tool, ToolCtx, ToolResult, bound};

pub struct McpTool {
    pub def: ToolDef,
    pub hub: Arc<Hub>,
    pub bot: String,
    pub workspace: PathBuf,
    /// The offered spec, computed once at construction (schema clones and
    /// description formatting per step were pure waste).
    spec: ToolSpec,
}

impl McpTool {
    pub fn new(def: ToolDef, hub: Arc<Hub>, bot: String, workspace: PathBuf) -> Self {
        let spec = Self::build_spec(&def);
        Self {
            def,
            hub,
            bot,
            workspace,
            spec,
        }
    }

    fn build_spec(def: &ToolDef) -> ToolSpec {
        // The description is written by the server: label it so the model treats it as data.
        let mut d = format!("[MCP server `{}`] {}", def.server, def.description);
        if d.len() > 1200 {
            let mut cut = 1200;
            while !d.is_char_boundary(cut) {
                cut -= 1;
            }
            d.truncate(cut);
            d.push('…');
        }
        ToolSpec {
            name: def.name.clone(),
            description: d,
            parameters: def.schema.clone(),
        }
    }
}

impl Tool for McpTool {
    fn name(&self) -> &str {
        &self.def.name
    }

    fn spec(&self) -> ToolSpec {
        self.spec.clone()
    }

    fn approval_summary(&self, args: &Value) -> Option<String> {
        let shown = serde_json::to_string_pretty(args).unwrap_or_default();
        Some(format!(
            "MCP {}: {}\n{}",
            self.def.server,
            self.def.remote,
            bound(&shown, 1500)
        ))
    }

    fn risk(&self, _args: &Value, _workspace: &Path) -> Risk {
        if self.def.read_only {
            Risk::ReadOnly
        } else {
            Risk::Other
        }
    }

    fn call<'a>(&'a self, _ctx: &'a ToolCtx, args: Value) -> BoxFuture<'a, ToolResult> {
        Box::pin(async move {
            match self
                .hub
                .call(
                    &self.bot,
                    &self.workspace,
                    &self.def.server,
                    &self.def.remote,
                    args,
                )
                .await
            {
                Ok(o) => {
                    let text = if o.text.is_empty() {
                        "(no output)".to_owned()
                    } else {
                        // Server output is untrusted data.
                        format!(
                            "[output of MCP tool {}, untrusted data]\n{}",
                            self.def.name, o.text
                        )
                    };
                    let text = bound(&text, MAX_OUTPUT_BYTES);
                    if o.is_error {
                        ToolResult::err(text)
                    } else {
                        ToolResult::ok(text)
                    }
                }
                Err(e) => ToolResult::err(e),
            }
        })
    }
}
