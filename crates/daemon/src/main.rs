use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use clap::Parser;
use tracing_subscriber::EnvFilter;
use wot_core::journal::Journal;
use wot_core::memory::MemoryStore;
use wot_core::paths;
use wot_core::store::Store;
use wot_daemon::{Daemon, recover, server, socket, web};

#[derive(Parser)]
#[command(name = "wotd", version, about = "sheys-wot daemon")]
struct Args {
    /// Socket to listen on (default: see `WOT_SOCKET`, else the data directory)
    #[arg(long)]
    socket: Option<PathBuf>,
    /// Address for the web UI; loopback only (default 127.0.0.1:7777, `WOT_WEB`; `off` disables it)
    #[arg(long)]
    web: Option<String>,
    /// Event-log database (default: <data dir>/wot.db)
    #[arg(long)]
    db: Option<PathBuf>,
}

#[cfg(unix)]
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

#[cfg(windows)]
async fn wait_for_signal() {
    use tokio::signal::windows::{ctrl_break, ctrl_c, ctrl_close, ctrl_shutdown};
    let (Ok(mut c), Ok(mut b), Ok(mut cl), Ok(mut sh)) =
        (ctrl_c(), ctrl_break(), ctrl_close(), ctrl_shutdown())
    else {
        std::future::pending::<()>().await;
        return;
    };
    tokio::select! {
        _ = c.recv() => {}
        _ = b.recv() => {}
        _ = cl.recv() => {}
        _ = sh.recv() => {}
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();

    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .with_writer(std::io::stderr)
        .init();
    // Turns and agent discovery need the user's real PATH; asking a login shell for it can take a
    // moment, so do it before anyone waits.
    std::thread::spawn(wot_core::user_path::user_path);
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

    let memory_path = paths::memory_db_path();
    let memory = Arc::new(
        MemoryStore::open(&memory_path)
            .with_context(|| format!("opening {}", memory_path.display()))?,
    );
    let daemon = Daemon::with_defaults(journal, memory);
    daemon.set_socket_path(socket_path.clone());
    daemon.set_work_door(daemon.work_door());
    let listener = socket::bind(&socket_path)
        .await
        .with_context(|| format!("binding {}", socket_path.display()))?;
    let pid_path = paths::pid_for(&socket_path);
    std::fs::write(&pid_path, std::process::id().to_string())
        .with_context(|| format!("writing {}", pid_path.display()))?;
    tracing::info!(socket = %socket_path.display(), db = %db_path.display(), version = env!("CARGO_PKG_VERSION"), "wotd ready");

    daemon.start_background();
    let serving = tokio::spawn(server::serve(listener, daemon.clone()));
    let web_setting = args
        .web
        .or_else(|| std::env::var("WOT_WEB").ok())
        .unwrap_or_else(|| "127.0.0.1:7777".to_owned());
    let web_serving = if web_setting == "off" {
        None
    } else {
        let addr: std::net::SocketAddr = web_setting.parse().with_context(|| {
            format!("--web {web_setting:?} is not an address like 127.0.0.1:7777")
        })?;
        match web::bind(addr).await {
            Ok(listener) => {
                tracing::info!(url = %format!("http://{addr}"), "web UI ready");
                daemon.set_web_addr(addr);
                Some(tokio::spawn(web::serve(listener, daemon.clone())))
            }
            // A busy port must not take the daemon (and every CLI session) down with it.
            Err(e) => {
                tracing::warn!(%addr, error = %e, "web UI disabled");
                None
            }
        }
    };
    wot_daemon::remote::start_saved(&daemon).await;
    wait_for_signal().await;
    tracing::info!("shutting down");
    daemon.shutdown();
    let _ = serving.await;
    if let Some(w) = web_serving {
        let _ = w.await;
    }

    // Give cancelled turns a moment to record that they were cancelled.
    for _ in 0..40 {
        if daemon.running_turns() == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    daemon.close_agents().await;
    let _ = std::fs::remove_file(&socket_path);
    let _ = std::fs::remove_file(&pid_path);
    Ok(())
}
