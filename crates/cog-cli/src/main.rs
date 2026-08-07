//! `cog` — the cog client. See docs/specs/spec-cli.md.
//! Thin wrapper; the client logic lives in the library.

fn main() {
    std::process::exit(cog_cli::run());
}
