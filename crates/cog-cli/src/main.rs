//! `cog` CLI.
//!
//! PROVISIONAL scaffold. Output is JSON on stdout. The command surface is a spec
//! decision — see `docs/backlog.md`. Only `hash-id` is wired up so far, to prove
//! the core/CLI/JSON path end to end.

use anyhow::Result;
use clap::{Parser, Subcommand};
use cog_core::{id, HashId};

#[derive(Parser)]
#[command(name = "cog", version, about = "Agent work orchestration and communication")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Derive a content-addressed id from the given content.
    HashId {
        /// Content to hash.
        content: String,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::HashId { content } => {
            // Demo only; real id derivation (creator, timestamp, nonce, adaptive
            // length, uniqueness loop) lives in cog-store once spec-cli lands.
            let id: HashId = id::HashId::derive(&[&content], id::MIN_LEN);
            let out = serde_json::json!({ "id": id.as_str() });
            println!("{}", serde_json::to_string(&out)?);
        }
    }
    Ok(())
}
