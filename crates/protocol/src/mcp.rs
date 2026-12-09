//! MCP server wire types: what clients send to configure servers and what they get back.
//! Credentials never appear here: env and headers hold `{{secret:NAME}}` placeholders.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Where a server is configured.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub enum McpScope {
    /// Every wot.
    Global,
    /// One wot.
    Wot,
}

/// A server definition: either local (`command`) or remote (`url`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct McpServerSpec {
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    #[serde(default)]
    pub oauth: bool,
    #[serde(default)]
    pub allow: Vec<String>,
    #[serde(default)]
    pub deny: Vec<String>,
    /// Believe the server's read-only hints (those tools run without asking).
    #[serde(default)]
    pub trust_read_only: bool,
}

/// One configured server and how it is doing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct McpServerInfo {
    pub name: String,
    pub scope: McpScope,
    /// The command line or URL.
    pub target: String,
    /// `connected` | `failed` | `needs_auth` | `off`.
    pub status: String,
    /// Why it failed, or the sign-in hint.
    #[serde(default)]
    pub detail: String,
    /// Tool names offered to the wot (`mcp__<server>__<tool>`).
    #[serde(default)]
    pub tools: Vec<String>,
    #[serde(default)]
    pub oauth: bool,
}
