use serde::{Deserialize, Serialize};
use ts_rs::TS;

macro_rules! id_type {
    ($(#[$m:meta])* $name:ident) => {
        $(#[$m])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
        #[ts(export, export_to = "../../../apps/web/src/generated/")]
        pub struct $name(pub String);

        impl $name {
            /// New time-ordered (UUIDv7) id.
            pub fn new() -> Self {
                Self(uuid::Uuid::now_v7().to_string())
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

id_type!(
    /// Correlates a client request with its `Ack` / `Error`.
    ReqId
);
id_type!(
    /// A conversation owned by exactly one bot.
    SessionId
);
id_type!(
    /// One user message and the agent work it triggers.
    TurnId
);
id_type!(
    /// A pending human approval.
    ApprovalId
);
id_type!(
    /// A single tool invocation inside a turn.
    ToolCallId
);

/// Name of a bot. Each bot has its own workspace, memory namespace, and
/// tool/secret allowlist (blast-radius isolation).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct BotId(pub String);

impl std::fmt::Display for BotId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
