//! `wotd`: the long-running daemon that owns sessions, the event log, approvals and
//! running turns. Clients (CLI, TUI, web, mobile) are thin renderers over its socket.

pub mod approvals;
pub mod daemon;
pub mod recover;
pub mod server;
pub mod socket;

pub use daemon::{Daemon, FixedProvider, LlmProvider, OpenCodeProvider};
