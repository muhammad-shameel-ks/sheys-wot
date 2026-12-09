//! Agent core: durable event log, state folding, and LLM clients.
//!
//! The core is UI-agnostic. It speaks only `wot-protocol` types.

pub mod agent;
pub mod compact;
pub mod credentials;
pub mod history;
pub mod journal;
pub mod llm;
pub mod memory;
pub mod paths;
pub mod settings;
pub mod skills;
pub mod skills_review;
pub mod state;
pub mod store;
pub mod stuck;
pub mod tools;

#[cfg(any(test, feature = "testing"))]
pub mod testing;
