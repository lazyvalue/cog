//! `cog` — the cog client. See docs/specs/spec-cli.md.
//!
//! A thin client: parse arguments, resolve configuration, make one HTTP request
//! to `cogd`, and print the JSON response. It holds no domain logic and keeps no
//! local state.

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use clap::{Parser, Subcommand, ValueEnum};
use serde_json::{json, Value};

/// Default server base URL when no flag, env, or config supplies one.
pub const DEFAULT_URL: &str = "http://127.0.0.1:7666";

/// The command-line surface. Mirrors the spec-cli command table exactly.
#[derive(Debug, Parser)]
#[command(name = "cog", version, about = "The cog client — talks to cogd over HTTP.")]
pub struct Cli {
    /// Server base URL (default http://127.0.0.1:7666).
    #[arg(long, global = true, env = "COG_ADDR")]
    pub server: Option<String>,

    /// Actor id for mutations (defaults to the OS user).
    #[arg(long, global = true, env = "COG_ACTOR")]
    pub actor: Option<String>,

    /// Print only this top-level field of a JSON-object response, raw.
    #[arg(long = "field", short = 'r', global = true)]
    pub field: Option<String>,

    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Graph commands.
    Graph {
        #[command(subcommand)]
        cmd: GraphCmd,
    },
    /// Node commands.
    Node {
        #[command(subcommand)]
        cmd: NodeCmd,
    },
    /// Edge commands.
    Edge {
        #[command(subcommand)]
        cmd: EdgeCmd,
    },
    /// Admin commands.
    Admin {
        #[command(subcommand)]
        cmd: AdminCmd,
    },
}

#[derive(Debug, Subcommand)]
pub enum GraphCmd {
    /// Create a graph.
    Create {
        name: String,
        #[arg(long)]
        description: Option<String>,
        /// Omega (terminal) node content: inline JSON, @file, or - for stdin.
        #[arg(long)]
        omega: Option<String>,
    },
    /// Edit a graph's name and/or description.
    Edit {
        id: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        description: Option<String>,
    },
    /// Seal a graph.
    Seal { id: String },
    /// Unseal a graph.
    Unseal { id: String },
    /// Mark a graph as a prototype.
    Prototype { id: String },
    /// Clear a graph's prototype mark.
    Unprototype { id: String },
    /// Clone a prototype graph into a new graph.
    Clone { source: String, target: String },
    /// List all graphs.
    List {
        /// List only prototype graphs.
        #[arg(long)]
        prototypes: bool,
    },
    /// Get a graph.
    Get { id: String },
    /// Get a graph's derived state.
    Status { id: String },
    /// List a graph's ready node ids.
    Ready { id: String },
    /// List a graph's island node ids.
    Islands { id: String },
    /// List a graph's nodes.
    Nodes {
        id: String,
        #[arg(long)]
        include_tombstoned: bool,
    },
    /// List a graph's edges.
    Edges { id: String },
    /// Read a graph's log.
    Log { id: String },
    /// Add a note directly to a graph.
    AddNote {
        id: String,
        /// The note's topic (a short label).
        #[arg(long)]
        topic: String,
        /// Note data: inline JSON, @file, or - for stdin.
        #[arg(long)]
        data: String,
    },
    /// Read notes owned directly by a graph, optionally filtered by topic.
    ReadNotes {
        id: String,
        #[arg(long)]
        topic: Option<String>,
    },
    /// Read notes owned by a graph's nodes, grouped by node.
    ReadNodeNotes {
        id: String,
        #[arg(long)]
        topic: Option<String>,
    },
    /// Render a graph as text (ascii by default, or mermaid). Prints the raw
    /// diagram, not JSON, so it can be piped.
    Render {
        id: String,
        #[arg(long)]
        mermaid: bool,
        /// Render the parallel frontiers (one wave per row) instead of the tree.
        #[arg(long)]
        frontiers: bool,
    },
    /// Import a whole graph (nodes + edges) from a spec: inline JSON, @file, or
    /// - for stdin.
    Import { spec: String },
    /// Reclaim a graph's expired (stale) claimed nodes.
    ReclaimStale { graph: String },
    /// Watch a graph's event stream, printing each event until interrupted.
    Watch { id: String },
}

#[derive(Debug, Subcommand)]
pub enum NodeCmd {
    /// Add a node to a graph.
    Add {
        graph: String,
        /// Human-readable node name (a display label).
        #[arg(long)]
        name: String,
        /// Node content: inline JSON, @file, or - for stdin.
        #[arg(long)]
        content: String,
    },
    /// Edit a node's content.
    Edit {
        id: String,
        /// Node content: inline JSON, @file, or - for stdin.
        #[arg(long)]
        content: String,
    },
    /// Remove (tombstone) a node.
    Remove { id: String },
    /// Claim a node.
    Claim { id: String },
    /// Claim the next ready node of a graph.
    ClaimNext {
        graph: String,
        /// Long-poll: wait up to this many seconds for a ready node before
        /// giving up (fractional seconds allowed).
        #[arg(long)]
        wait: Option<f64>,
        /// Bundle the claimed node's inputs into the response ({node, inputs}).
        #[arg(long)]
        with_inputs: bool,
    },
    /// Release a node.
    Release { id: String },
    /// Reopen a node.
    Reopen { id: String },
    /// Close a node with a resolution.
    Close {
        id: String,
        #[arg(long)]
        resolution: Resolution,
        /// Node output: inline JSON, @file, or - for stdin.
        #[arg(long)]
        output: Option<String>,
    },
    /// Extend a claimed node's lease (heartbeat).
    Heartbeat { id: String },
    /// Add a note to a node.
    AddNote {
        id: String,
        /// The note's topic (a short label).
        #[arg(long)]
        topic: String,
        /// Note data: inline JSON, @file, or - for stdin.
        #[arg(long)]
        data: String,
    },
    /// Read a node's notes, optionally filtered by topic.
    ReadNotes {
        id: String,
        #[arg(long)]
        topic: Option<String>,
    },
    /// Get a node.
    Get { id: String },
    /// Read a node's inputs (predecessors' outputs).
    Inputs { id: String },
    /// Read a node's log.
    Log { id: String },
}

#[derive(Debug, Subcommand)]
pub enum AdminCmd {
    /// Checkpoint the WAL into the database.
    Checkpoint,
}

#[derive(Debug, Subcommand)]
pub enum EdgeCmd {
    /// Add an edge.
    Add {
        graph: String,
        from: String,
        to: String,
    },
    /// Remove an edge.
    Remove {
        graph: String,
        from: String,
        to: String,
    },
}

/// A node close resolution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Resolution {
    Done,
    Failed,
    Abandoned,
}

impl Resolution {
    fn as_str(self) -> &'static str {
        match self {
            Resolution::Done => "done",
            Resolution::Failed => "failed",
            Resolution::Abandoned => "abandoned",
        }
    }
}

/// The HTTP method for a request. Kept minimal and transport-agnostic so the
/// command→request mapping is testable without a live server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
}

impl Method {
    /// A `POST` is a mutation and carries the actor header.
    pub fn is_mutation(self) -> bool {
        matches!(self, Method::Post)
    }
}

/// A resolved request: method, path relative to the base URL, and optional body.
#[derive(Debug, PartialEq)]
pub struct Request {
    pub method: Method,
    pub path: String,
    pub body: Option<Value>,
}

/// Values read from the nearest `.cog.config`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct FileConfig {
    pub url: Option<String>,
    pub actor: Option<String>,
}

/// Walk up from `start` (like `.git` discovery) and return the nearest
/// `.cog.config` path, if any.
pub fn find_config(start: &Path) -> Option<PathBuf> {
    let mut dir = Some(start);
    while let Some(d) = dir {
        let candidate = d.join(".cog.config");
        if candidate.is_file() {
            return Some(candidate);
        }
        dir = d.parent();
    }
    None
}

/// Find and parse the nearest `.cog.config`. Returns an empty config when none
/// exists.
pub fn load_config(start: &Path) -> Result<FileConfig> {
    match find_config(start) {
        Some(path) => {
            let text = fs::read_to_string(&path)
                .with_context(|| format!("reading {}", path.display()))?;
            parse_config(&text).with_context(|| format!("parsing {}", path.display()))
        }
        None => Ok(FileConfig::default()),
    }
}

/// Parse a `.cog.config`: a single `client` block with `url` and `actor`
/// string children.
pub fn parse_config(text: &str) -> Result<FileConfig> {
    let doc = kdl::KdlDocument::parse(text).map_err(|e| anyhow::anyhow!(e.to_string()))?;
    let mut cfg = FileConfig::default();
    if let Some(client) = doc.get("client") {
        if let Some(children) = client.children() {
            cfg.url = children
                .get_arg("url")
                .and_then(|v| v.as_string())
                .map(str::to_owned);
            cfg.actor = children
                .get_arg("actor")
                .and_then(|v| v.as_string())
                .map(str::to_owned);
        }
    }
    Ok(cfg)
}

/// Resolve the server URL: flag/env > config > default.
pub fn resolve_url(flag_or_env: Option<String>, config: &FileConfig) -> String {
    flag_or_env
        .or_else(|| config.url.clone())
        .unwrap_or_else(|| DEFAULT_URL.to_owned())
}

/// Resolve the actor: flag/env > config > OS user.
pub fn resolve_actor(flag_or_env: Option<String>, config: &FileConfig) -> String {
    flag_or_env
        .or_else(|| config.actor.clone())
        .or_else(os_user)
        .unwrap_or_else(|| "unknown".to_owned())
}

fn os_user() -> Option<String> {
    std::env::var("USER")
        .ok()
        .or_else(|| std::env::var("LOGNAME").ok())
        .filter(|s| !s.is_empty())
}

/// Resolve a JSON-input argument: inline JSON, `@path` to read a file, or `-`
/// to read stdin.
pub fn resolve_json_input(spec: &str) -> Result<Value> {
    let text = if spec == "-" {
        let mut s = String::new();
        std::io::stdin()
            .read_to_string(&mut s)
            .context("reading JSON input from stdin")?;
        s
    } else if let Some(path) = spec.strip_prefix('@') {
        fs::read_to_string(path).with_context(|| format!("reading JSON input from {path}"))?
    } else {
        spec.to_owned()
    };
    serde_json::from_str(&text).context("invalid JSON input")
}

/// Map a parsed command to its `(method, path, body)`. Resolves any JSON-input
/// arguments (inline, `@file`, or `-`).
pub fn build_request(command: &Command) -> Result<Request> {
    let req = match command {
        Command::Graph { cmd } => build_graph(cmd)?,
        Command::Node { cmd } => build_node(cmd)?,
        Command::Edge { cmd } => build_edge(cmd),
        Command::Admin { cmd } => build_admin(cmd),
    };
    Ok(req)
}

fn build_graph(cmd: &GraphCmd) -> Result<Request> {
    let req = match cmd {
        GraphCmd::Create {
            name,
            description,
            omega,
        } => {
            let mut body = json!({
                "name": name,
                "description": description.clone().unwrap_or_default(),
            });
            if let Some(omega) = omega {
                body["omega_content"] = resolve_json_input(omega)?;
            }
            post("/v1/graph/create", body)
        }
        GraphCmd::Edit {
            id,
            name,
            description,
        } => {
            let mut body = json!({ "id": id });
            if let Some(name) = name {
                body["name"] = json!(name);
            }
            if let Some(description) = description {
                body["description"] = json!(description);
            }
            post("/v1/graph/edit", body)
        }
        GraphCmd::Seal { id } => post("/v1/graph/seal", json!({ "id": id })),
        GraphCmd::Unseal { id } => post("/v1/graph/unseal", json!({ "id": id })),
        GraphCmd::Prototype { id } => post("/v1/graph/prototype", json!({ "id": id })),
        GraphCmd::Unprototype { id } => post("/v1/graph/unprototype", json!({ "id": id })),
        GraphCmd::Clone { source, target } => post(
            "/v1/graph/clone",
            json!({ "source": source, "target": target }),
        ),
        GraphCmd::List { prototypes } => {
            let path = if *prototypes {
                "/v1/graphs?prototype=true".to_owned()
            } else {
                "/v1/graphs".to_owned()
            };
            get(path)
        }
        GraphCmd::Get { id } => get(format!("/v1/graph/{id}")),
        GraphCmd::Status { id } => get(format!("/v1/graph/{id}/status")),
        GraphCmd::Ready { id } => get(format!("/v1/graph/{id}/ready")),
        GraphCmd::Islands { id } => get(format!("/v1/graph/{id}/islands")),
        GraphCmd::Nodes {
            id,
            include_tombstoned,
        } => {
            let path = if *include_tombstoned {
                format!("/v1/graph/{id}/nodes?include_tombstoned=true")
            } else {
                format!("/v1/graph/{id}/nodes")
            };
            get(path)
        }
        GraphCmd::Edges { id } => get(format!("/v1/graph/{id}/edges")),
        GraphCmd::Log { id } => get(format!("/v1/graph/{id}/log")),
        GraphCmd::AddNote { id, topic, data } => {
            cog_core::validate_topic(topic).map_err(|e| anyhow::anyhow!("invalid topic: {e}"))?;
            post(
                "/v1/graph/add-note",
                json!({ "graph": id, "topic": topic, "data": resolve_json_input(data)? }),
            )
        }
        GraphCmd::ReadNotes { id, topic } => {
            let path = match topic {
                Some(topic) => format!("/v1/graph/{id}/notes?topic={}", encode_query(topic)),
                None => format!("/v1/graph/{id}/notes"),
            };
            get(path)
        }
        GraphCmd::ReadNodeNotes { id, topic } => {
            let path = match topic {
                Some(topic) => format!("/v1/graph/{id}/node-notes?topic={}", encode_query(topic)),
                None => format!("/v1/graph/{id}/node-notes"),
            };
            get(path)
        }
        GraphCmd::Render { id, mermaid, frontiers } => {
            let mode = if *frontiers {
                "frontiers"
            } else if *mermaid {
                "mermaid"
            } else {
                "ascii"
            };
            get(format!("/v1/graph/{id}/render?mode={mode}"))
        }
        GraphCmd::Import { spec } => post("/v1/graph/import", resolve_json_input(spec)?),
        GraphCmd::ReclaimStale { graph } => {
            post("/v1/graph/reclaim-stale", json!({ "graph": graph }))
        }
        GraphCmd::Watch { id } => get(format!("/v1/graph/{id}/events")),
    };
    Ok(req)
}

fn build_node(cmd: &NodeCmd) -> Result<Request> {
    let req = match cmd {
        NodeCmd::Add {
            graph,
            name,
            content,
        } => post(
            "/v1/node/add",
            json!({ "graph": graph, "name": name, "content": resolve_json_input(content)? }),
        ),
        NodeCmd::Edit { id, content } => post(
            "/v1/node/edit",
            json!({ "node": id, "content": resolve_json_input(content)? }),
        ),
        NodeCmd::Remove { id } => post("/v1/node/remove", json!({ "node": id })),
        NodeCmd::Claim { id } => post("/v1/node/claim", json!({ "node": id })),
        NodeCmd::ClaimNext {
            graph,
            wait,
            with_inputs,
        } => {
            let mut params = Vec::new();
            if let Some(secs) = wait {
                params.push(format!("wait={secs}"));
            }
            if *with_inputs {
                params.push("with_inputs=true".to_owned());
            }
            let path = if params.is_empty() {
                "/v1/node/claim-next".to_owned()
            } else {
                format!("/v1/node/claim-next?{}", params.join("&"))
            };
            Request {
                method: Method::Post,
                path,
                body: Some(json!({ "graph": graph })),
            }
        }
        NodeCmd::Release { id } => post("/v1/node/release", json!({ "node": id })),
        NodeCmd::Reopen { id } => post("/v1/node/reopen", json!({ "node": id })),
        NodeCmd::Close {
            id,
            resolution,
            output,
        } => {
            let mut body = json!({ "node": id, "resolution": resolution.as_str() });
            if let Some(output) = output {
                body["output"] = resolve_json_input(output)?;
            }
            post("/v1/node/close", body)
        }
        NodeCmd::Heartbeat { id } => post("/v1/node/heartbeat", json!({ "node": id })),
        NodeCmd::AddNote { id, topic, data } => {
            cog_core::validate_topic(topic).map_err(|e| anyhow::anyhow!("invalid topic: {e}"))?;
            post(
                "/v1/node/add-note",
                json!({ "node": id, "topic": topic, "data": resolve_json_input(data)? }),
            )
        }
        NodeCmd::ReadNotes { id, topic } => {
            let path = match topic {
                Some(topic) => format!("/v1/node/{id}/notes?topic={}", encode_query(topic)),
                None => format!("/v1/node/{id}/notes"),
            };
            get(path)
        }
        NodeCmd::Get { id } => get(format!("/v1/node/{id}")),
        NodeCmd::Inputs { id } => get(format!("/v1/node/{id}/inputs")),
        NodeCmd::Log { id } => get(format!("/v1/node/{id}/log")),
    };
    Ok(req)
}

fn build_admin(cmd: &AdminCmd) -> Request {
    match cmd {
        AdminCmd::Checkpoint => Request {
            method: Method::Post,
            path: "/v1/admin/checkpoint".to_owned(),
            body: None,
        },
    }
}

fn build_edge(cmd: &EdgeCmd) -> Request {
    match cmd {
        EdgeCmd::Add { graph, from, to } => post(
            "/v1/edge/add",
            json!({ "graph": graph, "from": from, "to": to }),
        ),
        EdgeCmd::Remove { graph, from, to } => post(
            "/v1/edge/remove",
            json!({ "graph": graph, "from": from, "to": to }),
        ),
    }
}

/// Whether a command's successful response is printed raw (its `text` field)
/// rather than as verbatim JSON. Only `graph render` is raw, so its diagram can
/// be piped or pasted into a viewer.
fn is_render(command: &Command) -> bool {
    matches!(
        command,
        Command::Graph {
            cmd: GraphCmd::Render { .. }
        }
    )
}

/// Whether a command is `graph watch`, which streams Server-Sent Events instead
/// of reading one response body.
fn is_watch(command: &Command) -> bool {
    matches!(
        command,
        Command::Graph {
            cmd: GraphCmd::Watch { .. }
        }
    )
}

/// The payload of a Server-Sent Events `data:` line, if the line is one. Comment
/// (`:`) lines, blanks, and other fields return `None`. Factored out so the SSE
/// framing is testable without a live stream.
pub fn sse_data_line(line: &str) -> Option<&str> {
    let rest = line.strip_prefix("data:")?;
    Some(rest.strip_prefix(' ').unwrap_or(rest))
}

/// Whether a command is `node claim-next`, which has special response handling
/// (a `204` means "nothing ready" and exits `3` with no output).
fn is_claim_next(command: &Command) -> bool {
    matches!(
        command,
        Command::Node {
            cmd: NodeCmd::ClaimNext { .. }
        }
    )
}

/// The disposition of a `claim-next` response, chosen by HTTP status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaimNext {
    /// `200`: a node was claimed — print it and exit `0`.
    Node,
    /// `204`: nothing ready — print nothing and exit `3`.
    Empty,
    /// Any other status — print the error envelope and exit `1`.
    Error,
}

/// The `--wait` seconds of a `claim-next` command, if any; `None` for every
/// other command. Factored out so the request timeout is testable.
fn claim_next_wait(command: &Command) -> Option<f64> {
    match command {
        Command::Node {
            cmd: NodeCmd::ClaimNext { wait, .. },
        } => *wait,
        _ => None,
    }
}

/// The per-request timeout for a `claim-next` long-poll: the `wait` plus a
/// margin, so the client never times out before the server's own deadline.
/// `None` (no `--wait`) keeps reqwest's default timeout.
pub fn claim_next_timeout(wait: Option<f64>) -> Option<std::time::Duration> {
    wait.map(|secs| std::time::Duration::from_secs_f64(secs + 10.0))
}

/// Map a `claim-next` HTTP status to its disposition. Factored out so the
/// exit-code decision is testable without a live server.
pub fn claim_next_outcome(status: u16) -> ClaimNext {
    match status {
        200 => ClaimNext::Node,
        204 => ClaimNext::Empty,
        _ => ClaimNext::Error,
    }
}

/// Extract the raw `text` field from a render response body (`{"mode","text"}`).
fn extract_render_text(body: &str) -> Result<String> {
    let value: Value = serde_json::from_str(body).context("parsing render response")?;
    value
        .get("text")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .context("render response missing text field")
}

/// Extract one top-level `key` from a JSON-object response body, formatted raw:
/// a string prints unquoted; anything else prints as compact JSON. Errors when
/// the body is not an object or the key is absent.
fn extract_field(body: &str, key: &str) -> Result<String> {
    let value: Value = serde_json::from_str(body).context("parsing response")?;
    let object = value
        .as_object()
        .context("response is not a JSON object")?;
    let field = object
        .get(key)
        .with_context(|| format!("response has no field {key}"))?;
    match field {
        Value::String(s) => Ok(s.clone()),
        other => serde_json::to_string(other).context("serializing field value"),
    }
}

/// Print a successful response: the render diagram raw, a single field raw when
/// `--field` is set, or the whole JSON body otherwise.
fn print_success(text: &str, render: bool, field: Option<&str>) -> Result<()> {
    if render {
        println!("{}", extract_render_text(text)?);
    } else if let Some(key) = field {
        println!("{}", extract_field(text, key)?);
    } else {
        println!("{text}");
    }
    Ok(())
}

/// Percent-encode a value for use in a URL query string. A topic is free-form
/// (only newlines are barred), so characters like `&`, `=`, `#`, and `+` must be
/// escaped or the server would parse a truncated or wrong value. `NON_ALPHANUMERIC`
/// over-encodes but is always correct and round-trips through the server's decoder.
fn encode_query(value: &str) -> String {
    percent_encoding::utf8_percent_encode(value, percent_encoding::NON_ALPHANUMERIC).to_string()
}

fn get(path: String) -> Request {
    Request {
        method: Method::Get,
        path,
        body: None,
    }
}

fn post(path: &str, body: Value) -> Request {
    Request {
        method: Method::Post,
        path: path.to_owned(),
        body: Some(body),
    }
}

/// Parse arguments, resolve config, make one request, render the response.
/// Returns the process exit code.
pub fn run() -> i32 {
    let cli = Cli::parse();
    match execute(cli) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("cog: {e:#}");
            1
        }
    }
}

fn execute(cli: Cli) -> Result<i32> {
    let cwd = std::env::current_dir().context("resolving current directory")?;
    let config = load_config(&cwd)?;
    let url = resolve_url(cli.server, &config);
    let actor = resolve_actor(cli.actor, &config);

    let render = is_render(&cli.command);
    let claim_next = is_claim_next(&cli.command);
    let watch = is_watch(&cli.command);
    let field = cli.field.clone();
    let req = build_request(&cli.command)?;
    let full = format!("{}{}", url.trim_end_matches('/'), req.path);

    let client = reqwest::blocking::Client::new();
    let mut builder = match req.method {
        Method::Get => client.get(&full),
        Method::Post => {
            let mut b = client.post(&full).header("X-Cog-Actor", &actor);
            // A no-body mutation (e.g. admin checkpoint) sends no JSON body.
            if let Some(body) = req.body {
                b = b.json(&body);
            }
            b
        }
    };

    // The watch stream is long-lived; it must never carry a read timeout.
    if watch {
        return stream_watch(builder, &url);
    }

    // A `--wait` long-poll must not be cut off by the client's timeout before
    // the server's own deadline.
    if let Some(timeout) = claim_next_timeout(claim_next_wait(&cli.command)) {
        builder = builder.timeout(timeout);
    }

    let resp = match builder.send() {
        Ok(resp) => resp,
        Err(_) => {
            eprintln!("no cog server at {url}");
            return Ok(1);
        }
    };

    let status = resp.status();
    let text = resp.text().context("reading response body")?;

    if claim_next {
        return match claim_next_outcome(status.as_u16()) {
            ClaimNext::Node => {
                print_success(&text, render, field.as_deref())?;
                Ok(0)
            }
            ClaimNext::Empty => Ok(3),
            ClaimNext::Error => {
                eprintln!("{text}");
                Ok(1)
            }
        };
    }

    if status.is_success() {
        print_success(&text, render, field.as_deref())?;
        Ok(0)
    } else {
        eprintln!("{text}");
        Ok(1)
    }
}

/// Connect a `graph watch` request and print each SSE `data:` payload to stdout
/// as it arrives, one JSON object per line, until the connection closes or the
/// process is interrupted. Comment (`:`) and blank lines are ignored.
fn stream_watch(builder: reqwest::blocking::RequestBuilder, url: &str) -> Result<i32> {
    let resp = match builder.send() {
        Ok(resp) => resp,
        Err(_) => {
            eprintln!("no cog server at {url}");
            return Ok(1);
        }
    };

    if !resp.status().is_success() {
        let text = resp.text().context("reading response body")?;
        eprintln!("{text}");
        return Ok(1);
    }

    let mut stdout = std::io::stdout();
    let reader = BufReader::new(resp);
    for line in reader.lines() {
        let line = line.context("reading event stream")?;
        if let Some(payload) = sse_data_line(&line) {
            writeln!(stdout, "{payload}").context("writing event")?;
            stdout.flush().context("flushing event")?;
        }
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::Write;

    // ---- nearest .cog.config lookup + precedence ----

    #[test]
    fn find_config_walks_up() {
        let root = tempfile::tempdir().unwrap();
        let cfg = root.path().join(".cog.config");
        fs::write(&cfg, "client { url \"http://x\" }").unwrap();
        let deep = root.path().join("a/b/c");
        fs::create_dir_all(&deep).unwrap();

        let found = find_config(&deep).unwrap();
        assert_eq!(found, cfg);
    }

    #[test]
    fn find_config_none_when_absent() {
        let root = tempfile::tempdir().unwrap();
        assert!(find_config(root.path()).is_none());
    }

    #[test]
    fn parse_config_reads_client_block() {
        let cfg = parse_config("client {\n  actor \"scott\"\n  url \"http://h:1\"\n}").unwrap();
        assert_eq!(cfg.actor.as_deref(), Some("scott"));
        assert_eq!(cfg.url.as_deref(), Some("http://h:1"));
    }

    #[test]
    fn parse_config_empty_without_client() {
        assert_eq!(parse_config("").unwrap(), FileConfig::default());
    }

    #[test]
    fn url_precedence_flag_over_config() {
        let cfg = FileConfig {
            url: Some("http://config".into()),
            ..Default::default()
        };
        assert_eq!(
            resolve_url(Some("http://flag".into()), &cfg),
            "http://flag"
        );
    }

    #[test]
    fn url_falls_back_to_config_then_default() {
        let cfg = FileConfig {
            url: Some("http://config".into()),
            ..Default::default()
        };
        assert_eq!(resolve_url(None, &cfg), "http://config");
        assert_eq!(resolve_url(None, &FileConfig::default()), DEFAULT_URL);
    }

    #[test]
    fn actor_precedence_flag_over_config() {
        let cfg = FileConfig {
            actor: Some("cfg".into()),
            ..Default::default()
        };
        assert_eq!(resolve_actor(Some("flag".into()), &cfg), "flag");
        assert_eq!(resolve_actor(None, &cfg), "cfg");
    }

    // ---- JSON-input resolution ----

    #[test]
    fn json_input_inline() {
        let v = resolve_json_input("{\"a\":1}").unwrap();
        assert_eq!(v, json!({ "a": 1 }));
    }

    #[test]
    fn json_input_from_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("c.json");
        let mut f = fs::File::create(&path).unwrap();
        write!(f, "{{\"k\":\"v\"}}").unwrap();
        let v = resolve_json_input(&format!("@{}", path.display())).unwrap();
        assert_eq!(v, json!({ "k": "v" }));
    }

    #[test]
    fn json_input_invalid_errors() {
        assert!(resolve_json_input("not json").is_err());
    }

    // ---- command → (method, path, body) mapping ----

    fn req_of(args: &[&str]) -> Request {
        let cli = Cli::try_parse_from(args).unwrap();
        build_request(&cli.command).unwrap()
    }

    #[test]
    fn maps_graph_create() {
        let r = req_of(&["cog", "graph", "create", "plan", "--omega", "{\"t\":1}"]);
        assert_eq!(r.method, Method::Post);
        assert_eq!(r.path, "/v1/graph/create");
        assert_eq!(
            r.body.unwrap(),
            json!({ "name": "plan", "description": "", "omega_content": { "t": 1 } })
        );
    }

    #[test]
    fn maps_graph_list_and_get() {
        let list = req_of(&["cog", "graph", "list"]);
        assert_eq!(list.method, Method::Get);
        assert_eq!(list.path, "/v1/graphs");
        assert_eq!(list.body, None);

        let get = req_of(&["cog", "graph", "get", "g1"]);
        assert_eq!(get.path, "/v1/graph/g1");
    }

    #[test]
    fn maps_graph_list_prototypes() {
        let all = req_of(&["cog", "graph", "list", "--prototypes"]);
        assert_eq!(all.method, Method::Get);
        assert_eq!(all.path, "/v1/graphs?prototype=true");
        assert_eq!(all.body, None);
    }

    #[test]
    fn maps_graph_prototype_and_unprototype() {
        let proto = req_of(&["cog", "graph", "prototype", "g1"]);
        assert_eq!(proto.method, Method::Post);
        assert_eq!(proto.path, "/v1/graph/prototype");
        assert_eq!(proto.body.unwrap(), json!({ "id": "g1" }));

        let unproto = req_of(&["cog", "graph", "unprototype", "g1"]);
        assert_eq!(unproto.method, Method::Post);
        assert_eq!(unproto.path, "/v1/graph/unprototype");
        assert_eq!(unproto.body.unwrap(), json!({ "id": "g1" }));
    }

    #[test]
    fn maps_graph_clone() {
        let r = req_of(&["cog", "graph", "clone", "src", "dst"]);
        assert_eq!(r.method, Method::Post);
        assert_eq!(r.path, "/v1/graph/clone");
        assert_eq!(r.body.unwrap(), json!({ "source": "src", "target": "dst" }));
    }

    #[test]
    fn maps_graph_nodes_include_tombstoned() {
        let plain = req_of(&["cog", "graph", "nodes", "g1"]);
        assert_eq!(plain.path, "/v1/graph/g1/nodes");
        let all = req_of(&["cog", "graph", "nodes", "g1", "--include-tombstoned"]);
        assert_eq!(all.path, "/v1/graph/g1/nodes?include_tombstoned=true");
    }

    #[test]
    fn maps_node_add() {
        let r = req_of(&[
            "cog", "node", "add", "g1", "--name", "step one", "--content", "{\"x\":true}",
        ]);
        assert_eq!(r.method, Method::Post);
        assert_eq!(r.path, "/v1/node/add");
        assert_eq!(
            r.body.unwrap(),
            json!({ "graph": "g1", "name": "step one", "content": { "x": true } })
        );
    }

    #[test]
    fn maps_node_claim_next() {
        let r = req_of(&["cog", "node", "claim-next", "g1"]);
        assert_eq!(r.method, Method::Post);
        assert_eq!(r.path, "/v1/node/claim-next");
        assert_eq!(r.body.unwrap(), json!({ "graph": "g1" }));
    }

    #[test]
    fn maps_node_claim_next_with_wait() {
        let r = req_of(&["cog", "node", "claim-next", "g1", "--wait", "5"]);
        assert_eq!(r.method, Method::Post);
        assert_eq!(r.path, "/v1/node/claim-next?wait=5");
        assert_eq!(r.body.unwrap(), json!({ "graph": "g1" }));

        let frac = req_of(&["cog", "node", "claim-next", "g1", "--wait", "0.5"]);
        assert_eq!(frac.path, "/v1/node/claim-next?wait=0.5");
    }

    #[test]
    fn claim_next_wait_and_timeout() {
        let with = Cli::try_parse_from(["cog", "node", "claim-next", "g1", "--wait", "5"]).unwrap();
        assert_eq!(claim_next_wait(&with.command), Some(5.0));
        let without = Cli::try_parse_from(["cog", "node", "claim-next", "g1"]).unwrap();
        assert_eq!(claim_next_wait(&without.command), None);

        // The timeout covers the wait plus a margin; absent wait, no override.
        assert_eq!(
            claim_next_timeout(Some(5.0)),
            Some(std::time::Duration::from_secs(15))
        );
        assert_eq!(claim_next_timeout(None), None);
    }

    #[test]
    fn maps_graph_import() {
        let spec = json!({
            "name": "plan",
            "description": "d",
            "nodes": [{ "name": "a", "content": { "x": 1 } }],
            "edges": [{ "from": "a", "to": "omega" }],
        });
        let r = req_of(&["cog", "graph", "import", &spec.to_string()]);
        assert_eq!(r.method, Method::Post);
        assert_eq!(r.path, "/v1/graph/import");
        assert_eq!(r.body.unwrap(), spec);
    }

    // ---- claim-next exit-code decision ----

    #[test]
    fn claim_next_outcome_by_status() {
        assert_eq!(claim_next_outcome(200), ClaimNext::Node);
        assert_eq!(claim_next_outcome(204), ClaimNext::Empty);
        assert_eq!(claim_next_outcome(409), ClaimNext::Error);
    }

    #[test]
    fn claim_next_command_is_detected() {
        let cn = Cli::try_parse_from(["cog", "node", "claim-next", "g1"]).unwrap();
        assert!(is_claim_next(&cn.command));
        let claim = Cli::try_parse_from(["cog", "node", "claim", "n1"]).unwrap();
        assert!(!is_claim_next(&claim.command));
    }

    // ---- --field extraction ----

    #[test]
    fn field_extracts_string_unquoted() {
        let body = json!({ "id": "n7", "name": "a" }).to_string();
        assert_eq!(extract_field(&body, "id").unwrap(), "n7");
    }

    #[test]
    fn field_extracts_object_as_compact_json() {
        let body = json!({ "content": { "x": 1 }, "n": 3 }).to_string();
        assert_eq!(extract_field(&body, "content").unwrap(), "{\"x\":1}");
        assert_eq!(extract_field(&body, "n").unwrap(), "3");
    }

    #[test]
    fn field_missing_key_errors() {
        let body = json!({ "id": "n7" }).to_string();
        assert!(extract_field(&body, "nope").is_err());
    }

    #[test]
    fn field_non_object_errors() {
        assert!(extract_field("[1,2,3]", "id").is_err());
    }

    #[test]
    fn field_flag_parses_with_short_alias() {
        let long = Cli::try_parse_from(["cog", "--field", "id", "graph", "get", "g1"]).unwrap();
        assert_eq!(long.field.as_deref(), Some("id"));
        let short = Cli::try_parse_from(["cog", "-r", "id", "graph", "get", "g1"]).unwrap();
        assert_eq!(short.field.as_deref(), Some("id"));
    }

    #[test]
    fn maps_node_close() {
        let r = req_of(&["cog", "node", "close", "n1", "--resolution", "done"]);
        assert_eq!(r.path, "/v1/node/close");
        assert_eq!(r.body.unwrap(), json!({ "node": "n1", "resolution": "done" }));
    }

    #[test]
    fn maps_node_close_with_output() {
        let r = req_of(&[
            "cog", "node", "close", "n1", "--resolution", "done", "--output", "{\"y\":2}",
        ]);
        assert_eq!(r.path, "/v1/node/close");
        assert_eq!(
            r.body.unwrap(),
            json!({ "node": "n1", "resolution": "done", "output": { "y": 2 } })
        );
    }

    #[test]
    fn maps_node_reads() {
        assert_eq!(req_of(&["cog", "node", "get", "n1"]).path, "/v1/node/n1");
        assert_eq!(req_of(&["cog", "node", "log", "n1"]).path, "/v1/node/n1/log");
    }

    #[test]
    fn maps_node_inputs() {
        let r = req_of(&["cog", "node", "inputs", "n1"]);
        assert_eq!(r.method, Method::Get);
        assert_eq!(r.path, "/v1/node/n1/inputs");
        assert_eq!(r.body, None);
    }

    #[test]
    fn maps_node_claim_next_with_inputs() {
        let r = req_of(&["cog", "node", "claim-next", "g1", "--with-inputs"]);
        assert_eq!(r.method, Method::Post);
        assert_eq!(r.path, "/v1/node/claim-next?with_inputs=true");
        assert_eq!(r.body.unwrap(), json!({ "graph": "g1" }));

        let both = req_of(&[
            "cog", "node", "claim-next", "g1", "--wait", "30", "--with-inputs",
        ]);
        assert_eq!(both.path, "/v1/node/claim-next?wait=30&with_inputs=true");
        assert_eq!(both.body.unwrap(), json!({ "graph": "g1" }));
    }

    #[test]
    fn maps_node_add_note() {
        let r = req_of(&[
            "cog", "node", "add-note", "n1", "--topic", "deviation", "--data", "{\"why\":\"x\"}",
        ]);
        assert_eq!(r.method, Method::Post);
        assert_eq!(r.path, "/v1/node/add-note");
        assert_eq!(
            r.body.unwrap(),
            json!({ "node": "n1", "topic": "deviation", "data": { "why": "x" } })
        );
    }

    #[test]
    fn maps_node_read_notes_with_topic() {
        let r = req_of(&["cog", "node", "read-notes", "n1", "--topic", "deviation"]);
        assert_eq!(r.method, Method::Get);
        assert_eq!(r.path, "/v1/node/n1/notes?topic=deviation");
        assert_eq!(r.body, None);
    }

    #[test]
    fn read_notes_topic_is_percent_encoded() {
        // A topic with query-significant characters must be escaped, or the server
        // would parse `topic=before` and drop the rest.
        let r = req_of(&["cog", "node", "read-notes", "n1", "--topic", "a&b=c#d+e"]);
        assert_eq!(r.path, "/v1/node/n1/notes?topic=a%26b%3Dc%23d%2Be");
    }

    #[test]
    fn maps_node_read_notes_without_topic() {
        let r = req_of(&["cog", "node", "read-notes", "n1"]);
        assert_eq!(r.method, Method::Get);
        assert_eq!(r.path, "/v1/node/n1/notes");
        assert_eq!(r.body, None);
    }

    #[test]
    fn maps_graph_read_notes() {
        let add = req_of(&[
            "cog", "graph", "add-note", "g1", "--topic", "decision", "--data", "{\"why\":\"x\"}",
        ]);
        assert_eq!(add.method, Method::Post);
        assert_eq!(add.path, "/v1/graph/add-note");
        assert_eq!(
            add.body.unwrap(),
            json!({ "graph": "g1", "topic": "decision", "data": { "why": "x" } })
        );

        let with = req_of(&["cog", "graph", "read-notes", "g1", "--topic", "deviation"]);
        assert_eq!(with.method, Method::Get);
        assert_eq!(with.path, "/v1/graph/g1/notes?topic=deviation");
        assert_eq!(with.body, None);

        let without = req_of(&["cog", "graph", "read-notes", "g1"]);
        assert_eq!(without.method, Method::Get);
        assert_eq!(without.path, "/v1/graph/g1/notes");
        assert_eq!(without.body, None);

        let grouped = req_of(&[
            "cog", "graph", "read-node-notes", "g1", "--topic", "a&b",
        ]);
        assert_eq!(grouped.method, Method::Get);
        assert_eq!(grouped.path, "/v1/graph/g1/node-notes?topic=a%26b");
    }

    #[test]
    fn maps_edge_add() {
        let r = req_of(&["cog", "edge", "add", "g1", "a", "b"]);
        assert_eq!(r.method, Method::Post);
        assert_eq!(r.path, "/v1/edge/add");
        assert_eq!(r.body.unwrap(), json!({ "graph": "g1", "from": "a", "to": "b" }));
    }

    #[test]
    fn maps_graph_render() {
        let ascii = req_of(&["cog", "graph", "render", "g1"]);
        assert_eq!(ascii.method, Method::Get);
        assert_eq!(ascii.path, "/v1/graph/g1/render?mode=ascii");
        assert_eq!(ascii.body, None);

        let mermaid = req_of(&["cog", "graph", "render", "g1", "--mermaid"]);
        assert_eq!(mermaid.method, Method::Get);
        assert_eq!(mermaid.path, "/v1/graph/g1/render?mode=mermaid");
        assert_eq!(mermaid.body, None);

        let frontiers = req_of(&["cog", "graph", "render", "g1", "--frontiers"]);
        assert_eq!(frontiers.path, "/v1/graph/g1/render?mode=frontiers");
    }

    #[test]
    fn render_extracts_raw_text() {
        let body = json!({ "mode": "ascii", "text": "n1 [ready] -> n2" }).to_string();
        assert_eq!(extract_render_text(&body).unwrap(), "n1 [ready] -> n2");
    }

    #[test]
    fn render_missing_text_errors() {
        assert!(extract_render_text("{\"mode\":\"ascii\"}").is_err());
    }

    #[test]
    fn render_command_is_render_others_are_not() {
        let render = Cli::try_parse_from(["cog", "graph", "render", "g1"]).unwrap();
        assert!(is_render(&render.command));
        let get = Cli::try_parse_from(["cog", "graph", "get", "g1"]).unwrap();
        assert!(!is_render(&get.command));
    }

    #[test]
    fn maps_node_heartbeat() {
        let r = req_of(&["cog", "node", "heartbeat", "n1"]);
        assert_eq!(r.method, Method::Post);
        assert_eq!(r.path, "/v1/node/heartbeat");
        assert_eq!(r.body.unwrap(), json!({ "node": "n1" }));
    }

    #[test]
    fn maps_graph_reclaim_stale() {
        let r = req_of(&["cog", "graph", "reclaim-stale", "g1"]);
        assert_eq!(r.method, Method::Post);
        assert_eq!(r.path, "/v1/graph/reclaim-stale");
        assert_eq!(r.body.unwrap(), json!({ "graph": "g1" }));
    }

    #[test]
    fn maps_admin_checkpoint() {
        let r = req_of(&["cog", "admin", "checkpoint"]);
        assert_eq!(r.method, Method::Post);
        assert_eq!(r.path, "/v1/admin/checkpoint");
        assert_eq!(r.body, None);
    }

    #[test]
    fn maps_graph_watch() {
        let r = req_of(&["cog", "graph", "watch", "g1"]);
        assert_eq!(r.method, Method::Get);
        assert_eq!(r.path, "/v1/graph/g1/events");
        assert_eq!(r.body, None);
    }

    #[test]
    fn watch_command_is_detected() {
        let watch = Cli::try_parse_from(["cog", "graph", "watch", "g1"]).unwrap();
        assert!(is_watch(&watch.command));
        let get = Cli::try_parse_from(["cog", "graph", "get", "g1"]).unwrap();
        assert!(!is_watch(&get.command));
    }

    #[test]
    fn sse_data_line_extracts_payload() {
        assert_eq!(sse_data_line("data: {\"x\":1}"), Some("{\"x\":1}"));
        // No space after the colon is also valid SSE framing.
        assert_eq!(sse_data_line("data:{\"x\":1}"), Some("{\"x\":1}"));
    }

    #[test]
    fn sse_data_line_ignores_comments_and_blanks() {
        assert_eq!(sse_data_line(": keep-alive"), None);
        assert_eq!(sse_data_line(""), None);
        assert_eq!(sse_data_line("event: update"), None);
    }

    #[test]
    fn mutations_carry_actor_reads_do_not() {
        assert!(req_of(&["cog", "node", "remove", "n1"]).method.is_mutation());
        assert!(!req_of(&["cog", "graph", "list"]).method.is_mutation());
    }
}
