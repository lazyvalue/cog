//! `cogd` — the cog HTTP server. See docs/specs/spec-server.md.
//!
//! Resolves the database path (`--db` > `$COG_DB` > `$HOME/.cog/cog.db`),
//! opens the store (running migrations), and serves the API in the foreground on
//! `--addr` (default loopback `127.0.0.1:7666`) until killed.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use anyhow::Context;
use clap::Parser;
use cog_server::broker::{Broker, ProviderDriver};
use cog_server::provider::{ClaudeDriver, CodexDriver};
use cog_store::Store;

#[derive(Parser)]
#[command(name = "cogd", about = "The cog HTTP server")]
struct Cli {
    /// Database path. Falls back to $COG_DB, then $HOME/.cog/cog.db.
    #[arg(long, env = "COG_DB")]
    db: Option<PathBuf>,

    /// Address to bind.
    #[arg(long, default_value = "127.0.0.1:7666")]
    addr: SocketAddr,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    let db = resolve_db(cli.db)?;
    let cwd = std::env::current_dir().context("resolving current directory")?;
    let config = cog_server::config::load_config(&cwd)?;
    if let Some(parent) = db.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("creating database directory {}", parent.display()))?;
    }
    let store = Store::open_with_options(
        &db,
        config.valid_note_topics.clone(),
        config.agent_mail.entry_max_bytes,
    )
    .with_context(|| format!("opening database {}", db.display()))?;
    let state = Arc::new(Mutex::new(store));

    let drivers: Vec<Arc<dyn ProviderDriver>> = vec![
        Arc::new(CodexDriver::new(
            config.agent_mail.codex_command.clone(),
            config.agent_mail.codex_endpoint.clone(),
            config.agent_mail.completion_timeout_ms,
        )),
        Arc::new(ClaudeDriver::new(
            config.agent_mail.claude_command.clone(),
            config.agent_mail.completion_timeout_ms,
        )),
    ];
    let broker = Arc::new(Broker::new(
        state.clone(),
        config.agent_mail.clone(),
        drivers,
    ));
    let broker_wake = broker.wake_handle();
    let (broker_shutdown, broker_shutdown_rx) = tokio::sync::watch::channel(false);
    let broker_task = tokio::spawn(broker.run(broker_shutdown_rx));

    let listener = tokio::net::TcpListener::bind(cli.addr)
        .await
        .with_context(|| format!("binding {}", cli.addr))?;
    eprintln!("cogd: listening on {} (db {})", cli.addr, db.display());

    // Serve until SIGTERM/SIGINT, then drain in-flight requests. The store handle
    // outlives the router (built from a clone) so we can checkpoint after draining.
    let app = cog_server::build_app_with_mail_ready(state.clone(), broker_wake);
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;

    let _ = broker_shutdown.send(true);
    let _ = broker_task.await;

    // Drained: flush the WAL into the database so an abrupt restart loses nothing.
    {
        let store = state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Err(e) = store.checkpoint() {
            eprintln!("cogd: checkpoint on shutdown failed: {e}");
        }
    }
    eprintln!("cogd: checkpointed, exiting");
    Ok(())
}

/// Resolve when the process receives SIGINT (Ctrl-C) or SIGTERM. On non-unix
/// only Ctrl-C applies; the terminate branch never fires.
async fn shutdown_signal() {
    let ctrl_c = async {
        tokio::signal::ctrl_c()
            .await
            .expect("installing the Ctrl-C handler");
    };
    #[cfg(unix)]
    let terminate = async {
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("installing the SIGTERM handler")
            .recv()
            .await;
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {}
        _ = terminate => {}
    }
}

/// Resolve the database path. `--db`/`$COG_DB` (merged by clap) wins; otherwise
/// `$HOME/.cog/cog.db`.
fn resolve_db(explicit: Option<PathBuf>) -> anyhow::Result<PathBuf> {
    if let Some(path) = explicit {
        return Ok(path);
    }
    let home = std::env::var_os("HOME")
        .context("cannot resolve default database path: neither COG_DB nor HOME is set")?;
    Ok(PathBuf::from(home).join(".cog").join("cog.db"))
}
