//! Agent core: durable event log, state folding, and LLM clients.
//!
//! The core is UI-agnostic. It speaks only `wot-protocol` types.

pub mod agent;
pub mod attachments;
pub mod compact;
pub mod credentials;
pub mod greetings;
pub mod guardian;
pub mod history;
pub mod instructions;
pub mod jobs;
pub mod journal;
pub mod llm;
pub mod mcp;
pub mod memory;
pub mod paths;
pub mod settings;
pub mod skills;
pub mod skills_review;
pub mod state;
pub mod store;
pub mod stuck;
pub mod title;
pub mod tools;
pub mod user_path;
pub mod vault;
pub mod work;

#[cfg(any(test, feature = "testing"))]
pub mod testing;
