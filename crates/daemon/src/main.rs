use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use clap::Parser;
use tracing_subscriber::EnvFilter;
use wot_core::journal::Journal;
use wot_core::paths;
use wot_core::store::Store;
use wot_daemon::{Daemon, recover, server, socket};

#[derive(Parser)]
#[command(name = "wotd", version, about = "sheys-wot daemon")]
struct Args {
    /// Socket to listen on (default: see `WOT_SOCKET`, else the data directory)
    #[arg(long)]
    socket: Option<PathBuf>,
    /// Event-log database (default: <data dir>/wot.db)
    #[arg(long)]
    db: Option<PathBuf>,
}

async fn wait_for_signal() {
    use tokio::signal::unix::{SignalKind, signal};
    let (Ok(mut term), Ok(mut int)) = (
        signal(SignalKind::terminate()),
        signal(SignalKind::interrupt()),
    ) else {
        std::future::pending::<()>().await;
        return;
    };
    tokio::select! {
        _ = term.recv() => {}
        _ = int.recv() => {}
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .with_writer(std::io::stderr)
        .init();

    let args = Args::parse();
    let socket_path = args.socket.unwrap_or_else(paths::socket_path);
    let db_path = args.db.unwrap_or_else(paths::db_path);
    if let Some(dir) = db_path.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }

    let journal = Arc::new(Journal::new(
        Store::open(&db_path).with_context(|| format!("opening {}", db_path.display()))?,
    ));
    let repaired =
        recover::recover_interrupted(&journal).context("recovering interrupted sessions")?;
    if repaired > 0 {
        tracing::warn!(
            repaired,
            "closed out turns interrupted by the previous shutdown"
        );
    }

    let daemon = Daemon::with_defaults(journal);
    let listener = socket::bind(&socket_path)
        .await
        .with_context(|| format!("binding {}", socket_path.display()))?;
    let pid_path = socket_path.with_extension("pid");
    std::fs::write(&pid_path, std::process::id().to_string())
        .with_context(|| format!("writing {}", pid_path.display()))?;
    tracing::info!(socket = %socket_path.display(), db = %db_path.display(), version = env!("CARGO_PKG_VERSION"), "wotd ready");

    let serving = tokio::spawn(server::serve(listener, daemon.clone()));
    wait_for_signal().await;
    tracing::info!("shutting down");
    daemon.shutdown();
    let _ = serving.await;

    // Give cancelled turns a moment to record that they were cancelled.
    for _ in 0..40 {
        if daemon.running_turns() == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let _ = std::fs::remove_file(&socket_path);
    let _ = std::fs::remove_file(&pid_path);
    Ok(())
}
