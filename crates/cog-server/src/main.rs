//! `cogd` — the cog HTTP server. See docs/specs/spec-server.md.
//!
//! Resolves the database path (`--db` > `$COG_DB` > `$XDG_DATA_HOME/cog/cog.db`),
//! opens the store (running migrations), and serves the API in the foreground on
//! `--addr` (default loopback `127.0.0.1:7666`) until killed.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use anyhow::Context;
use clap::Parser;
use cog_store::Store;

#[derive(Parser)]
#[command(name = "cogd", about = "The cog HTTP server")]
struct Cli {
    /// Database path. Falls back to $COG_DB, then $XDG_DATA_HOME/cog/cog.db.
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
    if let Some(parent) = db.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("creating database directory {}", parent.display()))?;
        }
    }
    let store = Store::open(&db).with_context(|| format!("opening database {}", db.display()))?;
    let state = Arc::new(Mutex::new(store));

    let listener = tokio::net::TcpListener::bind(cli.addr)
        .await
        .with_context(|| format!("binding {}", cli.addr))?;
    eprintln!("cogd: listening on {} (db {})", cli.addr, db.display());

    // Serve until SIGTERM/SIGINT, then drain in-flight requests. The store handle
    // outlives the router (built from a clone) so we can checkpoint after draining.
    let app = cog_server::build_app(state.clone());
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;

    // Drained: flush the WAL into the database so an abrupt restart loses nothing.
    {
        let store = state.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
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
/// `$XDG_DATA_HOME/cog/cog.db`, with `$XDG_DATA_HOME` defaulting to
/// `$HOME/.local/share`.
fn resolve_db(explicit: Option<PathBuf>) -> anyhow::Result<PathBuf> {
    if let Some(path) = explicit {
        return Ok(path);
    }
    let data_home = match std::env::var_os("XDG_DATA_HOME") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => {
            let home = std::env::var_os("HOME").context(
                "cannot resolve default database path: neither COG_DB, XDG_DATA_HOME, nor HOME is set",
            )?;
            PathBuf::from(home).join(".local/share")
        }
    };
    Ok(data_home.join("cog").join("cog.db"))
}
