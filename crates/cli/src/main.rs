#[macro_use]
mod ui;
mod auth;
mod chat;
mod compact;
mod daemon_ctl;
mod job;
mod mcp;
mod memory;
mod prompt;
mod remote;
mod run;
mod secret;
mod sessions;
mod setup;
mod skills;
mod web;
mod work_mcp;
mod wots;

use std::process::ExitCode;

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(
    name = "wot",
    version,
    about = "sheys-wot: a low-footprint multi-bot agent"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// First-run wizard: sign in, name your default wot, optional model and preferences
    #[command(alias = "onboard")]
    Setup,
    /// Sign in: store and verify your OpenCode Go API key
    Login(auth::LoginArgs),
    /// Remove the stored API key
    Logout,
    /// Show which key is in use and your remaining allowance
    Status,
    /// Pick your default model (type to search), or list the models your key can use
    Models(auth::ModelsArgs),
    /// Choose how hard the model thinks (levels depend on the model; run `wot effort` to see yours)
    Effort(auth::EffortCmdArgs),
    /// Choose how much the agent may do without asking (ask / auto / yolo)
    Mode(auth::ModeCmdArgs),
    /// Turn background learning (skill review, idle dreaming, skill upkeep) on or off
    Passive(auth::PassiveArgs),
    /// View or edit the global system prompt applied to every bot
    Prompt(prompt::PromptArgs),
    /// Recurring jobs a wot owns: a sub-agent does a task, or a script runs (add, list, runs, ...)
    Job(job::JobArgs),
    /// API keys wots can use but never read (list, set, delete)
    Secret(secret::SecretArgs),
    /// MCP servers for wots, global or per wot (list, add, rm, enable, disable, refresh)
    Mcp(mcp::McpArgs),
    /// Runaway protection: stuck detector and per-run token cap
    Guard(auth::GuardArgs),
    /// Configure context compaction (method, window, the cheap summary model)
    Compaction(compact::CompactionArgs),
    /// Compact one session's history now
    Compact(compact::CompactArgs),
    /// Inspect a wot's long-term memory, or run a dream pass
    Memory(memory::MemoryArgs),
    /// Review a wot's skills and the proposals waiting for approval
    Skills(skills::SkillsArgs),
    /// Open the web UI (starts the daemon if needed)
    Web(web::WebArgs),
    /// Reach your wots from a phone through your own tunnel, end-to-end encrypted (on, off)
    Remote(remote::RemoteArgs),
    /// Show a one-time QR code that pairs a phone (after `wot remote on`)
    Pair,
    /// Paired phones (list, revoke)
    Devices(remote::DevicesArgs),
    /// Start a quick chat with the default wot (or --bot): a new session, a scratch directory
    Chat(chat::ChatArgs),
    /// List wots, or delete one (list, rm)
    Wots(wots::WotsArgs),
    /// Choose the wot quick chats open with
    DefaultBot(chat::DefaultBotArgs),
    /// Choose the model backend: api (OpenCode Go key) or an installed agent (claude-code, opencode, omp); `wot provider list` discovers them
    Provider(auth::ProviderArgs),
    /// Run one prompt through the agent in this directory
    Run(run::RunArgs),
    /// List sessions
    Sessions,
    /// Manage the background daemon (status, start, stop, restart)
    Daemon(daemon_ctl::DaemonArgs),
    /// The stdio MCP server wot gives its coding agents
    #[command(name = wot_core::work::tools::MCP_COMMAND, hide = true)]
    WorkMcp,
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    if matches!(cli.cmd, Cmd::Chat(_) | Cmd::Run(_) | Cmd::Web(_)) {
        // Fresh install on a terminal: offer the wizard first (never when scripted).
        if let Err(e) = setup::offer().await {
            eprintln!("{} {e:#}", ui::red("error:"));
            return ExitCode::FAILURE;
        }
    }
    let result = match cli.cmd {
        Cmd::Setup => setup::setup().await.map(|_| ExitCode::SUCCESS),
        Cmd::Login(a) => auth::login(a).await.map(|_| ExitCode::SUCCESS),
        Cmd::Logout => auth::logout().map(|_| ExitCode::SUCCESS),
        Cmd::Status => auth::status().await.map(|_| ExitCode::SUCCESS),
        Cmd::Models(a) => auth::models(a).await.map(|_| ExitCode::SUCCESS),
        Cmd::Effort(a) => auth::effort(a).await.map(|_| ExitCode::SUCCESS),
        Cmd::Mode(a) => auth::mode(a).map(|_| ExitCode::SUCCESS),
        Cmd::Passive(a) => auth::passive(a).map(|_| ExitCode::SUCCESS),
        Cmd::Prompt(a) => prompt::prompt(a).map(|_| ExitCode::SUCCESS),
        Cmd::Job(a) => job::job(a).await.map(|_| ExitCode::SUCCESS),
        Cmd::Secret(a) => secret::secret(a).await.map(|_| ExitCode::SUCCESS),
        Cmd::Mcp(a) => mcp::mcp(a).await.map(|_| ExitCode::SUCCESS),
        Cmd::Guard(a) => auth::guard(a).map(|_| ExitCode::SUCCESS),
        Cmd::Compaction(a) => compact::compaction(a).map(|_| ExitCode::SUCCESS),
        Cmd::Compact(a) => compact::compact(a).await.map(|_| ExitCode::SUCCESS),
        Cmd::Memory(a) => memory::memory(a).await.map(|_| ExitCode::SUCCESS),
        Cmd::Skills(a) => skills::skills(a).await.map(|_| ExitCode::SUCCESS),
        Cmd::Web(a) => web::web(a).await.map(|_| ExitCode::SUCCESS),
        Cmd::Remote(a) => remote::remote(a).await.map(|_| ExitCode::SUCCESS),
        Cmd::Pair => remote::pair().await.map(|_| ExitCode::SUCCESS),
        Cmd::Devices(a) => remote::devices(a).await.map(|_| ExitCode::SUCCESS),
        Cmd::Chat(a) => chat::chat(a).await,
        Cmd::Wots(a) => wots::wots(a).await.map(|_| ExitCode::SUCCESS),
        Cmd::DefaultBot(a) => chat::default_bot(a).map(|_| ExitCode::SUCCESS),
        Cmd::Provider(a) => auth::provider(a).await.map(|_| ExitCode::SUCCESS),
        Cmd::Run(a) => run::run(a).await,
        Cmd::Sessions => sessions::sessions().await.map(|_| ExitCode::SUCCESS),
        Cmd::Daemon(a) => daemon_ctl::daemon(a).await.map(|_| ExitCode::SUCCESS),
        Cmd::WorkMcp => work_mcp::serve().await.map(|_| ExitCode::SUCCESS),
    };
    match result {
        Ok(code) => code,
        Err(e) => {
            // Ctrl-C inside a prompt: the prompt already drew its own cancel message.
            let interrupted = e
                .chain()
                .filter_map(|c| c.downcast_ref::<std::io::Error>())
                .any(|io| io.kind() == std::io::ErrorKind::Interrupted);
            if interrupted {
                return ExitCode::from(130);
            }
            eprintln!("{} {e:#}", ui::red("error:"));
            ExitCode::FAILURE
        }
    }
}
