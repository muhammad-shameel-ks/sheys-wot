//! `wotd`: the long-running daemon that owns sessions, the event log, approvals and
//! running turns. Clients (CLI, TUI, web, mobile) are thin renderers over its socket.

pub mod approvals;
pub mod bots;
pub mod daemon;
pub mod jobs;
pub mod mcp;
pub mod recover;
pub mod remote;
pub mod server;
pub mod socket;
pub mod tasks;
pub mod web;
pub mod work;

pub use daemon::{ConfiguredProvider, Daemon, FixedProvider, LlmProvider, OpenCodeProvider};
