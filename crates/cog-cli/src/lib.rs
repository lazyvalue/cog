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
use serde_json::{Value, json};

/// Default server base URL when no flag, env, or config supplies one.
pub const DEFAULT_URL: &str = "http://127.0.0.1:7666";

/// The command-line surface. Mirrors the spec-cli command table exactly.
#[derive(Debug, Parser)]
#[command(
    name = "cog",
    version,
    about = "The cog client — talks to cogd over HTTP."
)]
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
    /// Recall or follow the installation-wide mutation event feed.
    Events {
        /// Return only events after this installation cursor.
        #[arg(long)]
        since: Option<i64>,
        /// Return at most this many initial events (oldest first).
        #[arg(long)]
        limit: Option<i64>,
        /// Include only these mutation kinds (repeatable).
        #[arg(long)]
        kind: Vec<String>,
        /// Include only these entity kinds (repeatable).
        #[arg(long = "entity-kind")]
        entity_kinds: Vec<String>,
        /// Include events affecting an exact Topic Address or recursive Topic path.
        #[arg(long)]
        topic: Option<String>,
        /// Include events affecting one Agent Address.
        #[arg(long)]
        address: Option<String>,
        /// Replay then follow new events as Server-Sent Events.
        #[arg(long)]
        follow: bool,
    },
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
    /// Configuration inspection commands.
    Config {
        #[command(subcommand)]
        cmd: ConfigCmd,
    },
    /// Agent Address directory and delivery commands.
    Address {
        #[command(subcommand)]
        cmd: AddressCmd,
    },
    /// Durable inter-agent Mail commands.
    Mail {
        #[command(subcommand)]
        cmd: MailCmd,
    },
    /// Fetch-only system-wide Bulletin commands.
    Bulletin {
        #[command(subcommand)]
        cmd: BulletinCmd,
    },
    /// Hierarchical Topic addressing commands.
    Topic {
        #[command(subcommand)]
        cmd: TopicCmd,
    },
    /// Shared append-only Chat commands.
    Chat {
        #[command(subcommand)]
        cmd: ChatCmd,
    },
    /// Typed Cog Object lookup commands.
    Object {
        #[command(subcommand)]
        cmd: ObjectCmd,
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
        /// Bind the new graph to a Topic Address (repeatable).
        #[arg(long = "topic")]
        topics: Vec<String>,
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
    /// Read a graph's log, or (with --follow) stream it live as an event feed.
    Log {
        id: String,
        /// Return only entries after this seq (forward-only).
        #[arg(long)]
        since: Option<i64>,
        /// Return at most this many entries (oldest first).
        #[arg(long)]
        limit: Option<i64>,
        /// Include only these entry kinds (repeatable; default: all kinds).
        #[arg(long)]
        kind: Vec<String>,
        /// Stream new entries live as an SSE feed until interrupted.
        #[arg(long)]
        follow: bool,
    },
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
    /// Read a node's log, or (with --follow) stream it live as an event feed.
    Log {
        id: String,
        /// Return only entries after this seq (forward-only).
        #[arg(long)]
        since: Option<i64>,
        /// Return at most this many entries (oldest first).
        #[arg(long)]
        limit: Option<i64>,
        /// Include only these entry kinds (repeatable; default: all kinds).
        #[arg(long)]
        kind: Vec<String>,
        /// Stream new entries live as an SSE feed until interrupted.
        #[arg(long)]
        follow: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum AdminCmd {
    /// Checkpoint the WAL into the database.
    Checkpoint,
}

#[derive(Debug, Subcommand)]
pub enum ConfigCmd {
    /// Show the running server's effective valid note topics.
    ValidTopics,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum AddressProvider {
    Codex,
    Claude,
}

impl AddressProvider {
    fn as_str(self) -> &'static str {
        match self {
            AddressProvider::Codex => "codex",
            AddressProvider::Claude => "claude",
        }
    }
}

#[derive(Debug, Subcommand)]
pub enum AddressCmd {
    /// Register or recover the address bound to one provider session.
    Register {
        #[arg(long)]
        name: String,
        #[arg(long)]
        provider: AddressProvider,
        #[arg(long)]
        session: String,
        #[arg(long)]
        cwd: String,
    },
    /// List the installation-wide address directory.
    List,
    /// Get one address.
    Get { id: String },
    /// Terminally retire one address.
    Retire { id: String },
    /// Show presence, cursor, retry, and block state.
    DeliveryStatus { id: String },
    /// Clear a delivery block and ask the broker to retry.
    RetryDelivery { id: String },
    /// Explicitly skip the currently blocked event.
    SkipDelivery { id: String, event_id: i64 },
}

#[derive(Debug, Subcommand)]
pub enum MailCmd {
    /// Create Mail and its first entry; omitting --to creates a Bulletin.
    Create {
        #[arg(long)]
        name: String,
        #[arg(long)]
        from: String,
        #[arg(long = "to")]
        to: Vec<String>,
        /// Opaque entry content: inline JSON, @file, or - for stdin.
        #[arg(long)]
        content: String,
        /// Typed object reference as kind:id (repeatable).
        #[arg(long = "ref")]
        references: Vec<String>,
        /// Bind the new Bulletin to a Topic Address (repeatable).
        #[arg(long = "topic")]
        topics: Vec<String>,
    },
    /// Append an immutable entry to existing Mail.
    AddEntry {
        mail: String,
        #[arg(long)]
        from: String,
        /// Opaque entry content: inline JSON, @file, or - for stdin.
        #[arg(long)]
        content: String,
        /// Typed object reference as kind:id (repeatable).
        #[arg(long = "ref")]
        references: Vec<String>,
    },
    /// Get Mail with all entries and one-level reference resolution.
    Get { id: String },
    /// List Mail discovery rows.
    List,
    /// Read addressed entries for one address.
    Inbox {
        address: String,
        #[arg(long)]
        since: Option<i64>,
        #[arg(long)]
        limit: Option<i64>,
    },
    /// Explicitly fetch system-wide Bulletins.
    Bulletins {
        #[arg(long)]
        since: Option<i64>,
        #[arg(long)]
        limit: Option<i64>,
    },
}

#[derive(Debug, Subcommand)]
pub enum BulletinCmd {
    /// Create a Bulletin at one hierarchical Topic Address.
    Create {
        address: String,
        /// Display name; defaults to the Topic Address leaf key.
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        from: String,
        /// Opaque entry content: inline JSON, @file, or - for stdin.
        #[arg(long)]
        content: String,
        /// Typed object reference as kind:locator (repeatable).
        #[arg(long = "ref")]
        references: Vec<String>,
    },
    /// Get a Bulletin by Object ID or Topic Address.
    Get { bulletin: String },
    /// Append an immutable update to a Bulletin.
    AddEntry {
        bulletin: String,
        #[arg(long)]
        from: String,
        /// Opaque entry content: inline JSON, @file, or - for stdin.
        #[arg(long)]
        content: String,
        /// Typed object reference as kind:locator (repeatable).
        #[arg(long = "ref")]
        references: Vec<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum TopicKind {
    Graph,
    Bulletin,
    Chat,
}

impl TopicKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Graph => "graph",
            Self::Bulletin => "bulletin",
            Self::Chat => "chat",
        }
    }
}

#[derive(Debug, Subcommand)]
pub enum TopicCmd {
    /// Resolve one exact Topic Address and expand its target.
    Resolve { address: String },
    /// Recursively list live bindings below a Topic path.
    List {
        prefix: String,
        #[arg(long)]
        kind: Option<TopicKind>,
        #[arg(long)]
        after: Option<String>,
        #[arg(long)]
        limit: Option<i64>,
    },
    /// Bind one immutable Topic Address to an object.
    Bind {
        address: String,
        #[arg(long)]
        graph: Option<String>,
        #[arg(long)]
        bulletin: Option<String>,
        #[arg(long)]
        chat: Option<String>,
    },
    /// Tombstone one Topic binding permanently.
    Remove { address: String },
}

#[derive(Debug, Subcommand)]
pub enum ChatCmd {
    /// Create a Chat at a Topic Address and auto-join its creator.
    Create {
        address: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        from: String,
        /// Bind an additional Topic Address atomically (repeatable).
        #[arg(long = "address")]
        addresses: Vec<String>,
    },
    /// Join an Agent Address to receive future entries and send messages.
    Join {
        chat: String,
        #[arg(long)]
        address: String,
    },
    /// Leave a Chat, stopping automatic delivery and sending permission.
    Leave {
        chat: String,
        #[arg(long)]
        address: String,
    },
    /// List current members.
    Members { chat: String },
    /// Send an immutable entry as a current member.
    Send {
        chat: String,
        #[arg(long)]
        from: String,
        #[arg(long)]
        content: String,
        #[arg(long = "ref")]
        references: Vec<String>,
    },
    /// Get the complete Chat object.
    Get { chat: String },
    /// Replay Chat history without changing delivery state.
    History {
        chat: String,
        #[arg(long)]
        since: Option<i64>,
        #[arg(long)]
        limit: Option<i64>,
    },
}

#[derive(Debug, Subcommand)]
pub enum ObjectCmd {
    /// Resolve one typed Cog Object.
    Get { kind: String, id: String },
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
            let text =
                fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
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
    if let Some(client) = doc.get("client")
        && let Some(children) = client.children()
    {
        cfg.url = children
            .get_arg("url")
            .and_then(|v| v.as_string())
            .map(str::to_owned);
        cfg.actor = children
            .get_arg("actor")
            .and_then(|v| v.as_string())
            .map(str::to_owned);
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
        Command::Events {
            since,
            limit,
            kind,
            entity_kinds,
            topic,
            address,
            follow,
        } => get(format!(
            "/v1/events{}",
            installation_event_query(since, limit, kind, entity_kinds, topic, address, *follow,)?
        )),
        Command::Graph { cmd } => build_graph(cmd)?,
        Command::Node { cmd } => build_node(cmd)?,
        Command::Edge { cmd } => build_edge(cmd),
        Command::Admin { cmd } => build_admin(cmd),
        Command::Config { cmd } => build_config(cmd),
        Command::Address { cmd } => build_address(cmd),
        Command::Mail { cmd } => build_mail(cmd)?,
        Command::Bulletin { cmd } => build_bulletin(cmd)?,
        Command::Topic { cmd } => build_topic(cmd)?,
        Command::Chat { cmd } => build_chat(cmd)?,
        Command::Object { cmd } => build_object(cmd),
    };
    Ok(req)
}

#[allow(clippy::too_many_arguments)]
fn installation_event_query(
    since: &Option<i64>,
    limit: &Option<i64>,
    kinds: &[String],
    entity_kinds: &[String],
    topic: &Option<String>,
    address: &Option<String>,
    follow: bool,
) -> Result<String> {
    let mut parts = Vec::new();
    if let Some(since) = since {
        parts.push(format!("since={since}"));
    }
    if let Some(limit) = limit {
        parts.push(format!("limit={limit}"));
    }
    for kind in kinds {
        parts.push(format!("kind={}", encode_query(kind)));
    }
    for kind in entity_kinds {
        parts.push(format!("entity_kind={}", encode_query(kind)));
    }
    if let Some(topic) = topic {
        let unmarked = topic.strip_prefix('%').unwrap_or(topic);
        if unmarked.contains("::") {
            unmarked
                .parse::<cog_core::TopicAddress>()
                .map_err(|error| anyhow::anyhow!("invalid Topic Address: {error}"))?;
        } else {
            unmarked
                .parse::<cog_core::TopicPath>()
                .map_err(|error| anyhow::anyhow!("invalid Topic path: {error}"))?;
        }
        parts.push(format!("topic={}", encode_query(topic)));
    }
    if let Some(address) = address {
        parts.push(format!("address={}", encode_query(address)));
    }
    if follow {
        parts.push("follow=true".to_owned());
    }
    Ok(if parts.is_empty() {
        String::new()
    } else {
        format!("?{}", parts.join("&"))
    })
}

fn build_graph(cmd: &GraphCmd) -> Result<Request> {
    let req = match cmd {
        GraphCmd::Create {
            name,
            description,
            omega,
            topics,
        } => {
            let mut body = json!({
                "name": name,
                "description": description.clone().unwrap_or_default(),
            });
            if let Some(omega) = omega {
                body["omega_content"] = resolve_json_input(omega)?;
            }
            if !topics.is_empty() {
                body["topics"] = json!(topics);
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
        GraphCmd::Get { id } => get(format!("/v1/graph/{}", encode_path_segment(id))),
        GraphCmd::Status { id } => get(format!("/v1/graph/{}/status", encode_path_segment(id))),
        GraphCmd::Ready { id } => get(format!("/v1/graph/{}/ready", encode_path_segment(id))),
        GraphCmd::Islands { id } => get(format!("/v1/graph/{}/islands", encode_path_segment(id))),
        GraphCmd::Nodes {
            id,
            include_tombstoned,
        } => {
            let path = if *include_tombstoned {
                format!(
                    "/v1/graph/{}/nodes?include_tombstoned=true",
                    encode_path_segment(id)
                )
            } else {
                format!("/v1/graph/{}/nodes", encode_path_segment(id))
            };
            get(path)
        }
        GraphCmd::Edges { id } => get(format!("/v1/graph/{}/edges", encode_path_segment(id))),
        GraphCmd::Log {
            id,
            since,
            limit,
            kind,
            follow,
        } => get(format!(
            "/v1/graph/{}/log{}",
            encode_path_segment(id),
            log_query(since, limit, kind, *follow)
        )),
        GraphCmd::AddNote { id, topic, data } => {
            cog_core::validate_topic(topic).map_err(|e| anyhow::anyhow!("invalid topic: {e}"))?;
            post(
                "/v1/graph/add-note",
                json!({ "graph": id, "topic": topic, "data": resolve_json_input(data)? }),
            )
        }
        GraphCmd::ReadNotes { id, topic } => {
            let path = match topic {
                Some(topic) => format!(
                    "/v1/graph/{}/notes?topic={}",
                    encode_path_segment(id),
                    encode_query(topic)
                ),
                None => format!("/v1/graph/{}/notes", encode_path_segment(id)),
            };
            get(path)
        }
        GraphCmd::ReadNodeNotes { id, topic } => {
            let path = match topic {
                Some(topic) => format!(
                    "/v1/graph/{}/node-notes?topic={}",
                    encode_path_segment(id),
                    encode_query(topic)
                ),
                None => format!("/v1/graph/{}/node-notes", encode_path_segment(id)),
            };
            get(path)
        }
        GraphCmd::Render {
            id,
            mermaid,
            frontiers,
        } => {
            let mode = if *frontiers {
                "frontiers"
            } else if *mermaid {
                "mermaid"
            } else {
                "ascii"
            };
            get(format!(
                "/v1/graph/{}/render?mode={mode}",
                encode_path_segment(id)
            ))
        }
        GraphCmd::Import { spec } => post("/v1/graph/import", resolve_json_input(spec)?),
        GraphCmd::ReclaimStale { graph } => {
            post("/v1/graph/reclaim-stale", json!({ "graph": graph }))
        }
        GraphCmd::Watch { id } => get(format!("/v1/graph/{}/events", encode_path_segment(id))),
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
        NodeCmd::Log {
            id,
            since,
            limit,
            kind,
            follow,
        } => get(format!(
            "/v1/node/{id}/log{}",
            log_query(since, limit, kind, *follow)
        )),
    };
    Ok(req)
}

/// Build the event-feed query string for a `log` command. Returns "" when no
/// filter or follow is set, otherwise a `?`-prefixed string. `kind` is repeated
/// once per value; `since`/`limit` appear at most once.
fn log_query(since: &Option<i64>, limit: &Option<i64>, kinds: &[String], follow: bool) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(s) = since {
        parts.push(format!("since={s}"));
    }
    if let Some(l) = limit {
        parts.push(format!("limit={l}"));
    }
    for k in kinds {
        parts.push(format!("kind={}", encode_query(k)));
    }
    if follow {
        parts.push("follow=true".to_string());
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!("?{}", parts.join("&"))
    }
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

fn build_config(cmd: &ConfigCmd) -> Request {
    match cmd {
        ConfigCmd::ValidTopics => get("/v1/config/valid-topics".to_owned()),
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

fn build_address(cmd: &AddressCmd) -> Request {
    match cmd {
        AddressCmd::Register {
            name,
            provider,
            session,
            cwd,
        } => post(
            "/v1/address/register",
            json!({"name":name,"provider":provider.as_str(),"session":session,"cwd":cwd}),
        ),
        AddressCmd::List => get("/v1/addresses".to_owned()),
        AddressCmd::Get { id } => get(format!("/v1/address/{id}")),
        AddressCmd::Retire { id } => post("/v1/address/retire", json!({"id":id})),
        AddressCmd::DeliveryStatus { id } => get(format!("/v1/address/{id}/delivery-status")),
        AddressCmd::RetryDelivery { id } => post("/v1/address/retry-delivery", json!({"id":id})),
        AddressCmd::SkipDelivery { id, event_id } => post(
            "/v1/address/skip-delivery",
            json!({"id":id,"event_id":event_id}),
        ),
    }
}

fn build_mail(cmd: &MailCmd) -> Result<Request> {
    Ok(match cmd {
        MailCmd::Create {
            name,
            from,
            to,
            content,
            references,
            topics,
        } => {
            let mut body = json!({"name":name,"from":from,"to":to,
                "content":resolve_json_input(content)?,
                "references":parse_references(references)?});
            if !topics.is_empty() {
                body["topics"] = json!(topics);
            }
            post("/v1/mail/create", body)
        }
        MailCmd::AddEntry {
            mail,
            from,
            content,
            references,
        } => post(
            "/v1/mail/add-entry",
            json!({"mail":mail,"from":from,"content":resolve_json_input(content)?,
                "references":parse_references(references)?}),
        ),
        MailCmd::Get { id } => get(format!("/v1/mail/{}", encode_path_segment(id))),
        MailCmd::List => get("/v1/mails".to_owned()),
        MailCmd::Inbox {
            address,
            since,
            limit,
        } => get(format!(
            "/v1/mail/inbox/{address}{}",
            feed_query(since, limit)
        )),
        MailCmd::Bulletins { since, limit } => {
            get(format!("/v1/mail/bulletins{}", feed_query(since, limit)))
        }
    })
}

fn build_bulletin(cmd: &BulletinCmd) -> Result<Request> {
    Ok(match cmd {
        BulletinCmd::Create {
            address,
            name,
            from,
            content,
            references,
        } => {
            let topic = address
                .parse::<cog_core::TopicAddress>()
                .map_err(|error| anyhow::anyhow!("invalid Topic Address: {error}"))?;
            post(
                "/v1/mail/create",
                json!({
                    "name":name.as_deref().unwrap_or_else(|| topic.leaf_key()),
                    "from":from,
                    "to":[],
                    "content":resolve_json_input(content)?,
                    "references":parse_references(references)?,
                    "topics":[topic],
                }),
            )
        }
        BulletinCmd::Get { bulletin } => get(format!("/v1/mail/{}", encode_path_segment(bulletin))),
        BulletinCmd::AddEntry {
            bulletin,
            from,
            content,
            references,
        } => post(
            "/v1/mail/add-entry",
            json!({"mail":bulletin,"from":from,"content":resolve_json_input(content)?,
                "references":parse_references(references)?}),
        ),
    })
}

fn build_topic(cmd: &TopicCmd) -> Result<Request> {
    Ok(match cmd {
        TopicCmd::Resolve { address } => get(format!(
            "/v1/topic/resolve?address={}",
            encode_query(address)
        )),
        TopicCmd::List {
            prefix,
            kind,
            after,
            limit,
        } => {
            let mut parts = vec![format!("prefix={}", encode_query(prefix))];
            if let Some(kind) = kind {
                parts.push(format!("kind={}", kind.as_str()));
            }
            if let Some(after) = after {
                parts.push(format!("after={}", encode_query(after)));
            }
            if let Some(limit) = limit {
                parts.push(format!("limit={limit}"));
            }
            get(format!("/v1/topics?{}", parts.join("&")))
        }
        TopicCmd::Bind {
            address,
            graph,
            bulletin,
            chat,
        } => {
            let targets = [
                graph.as_ref().map(|id| (TopicKind::Graph, id)),
                bulletin.as_ref().map(|id| (TopicKind::Bulletin, id)),
                chat.as_ref().map(|id| (TopicKind::Chat, id)),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>();
            anyhow::ensure!(
                targets.len() == 1,
                "topic bind requires exactly one of --graph, --bulletin, or --chat"
            );
            let (kind, object) = targets[0];
            post(
                "/v1/topic/bind",
                json!({"address":address,"kind":kind.as_str(),"object":object}),
            )
        }
        TopicCmd::Remove { address } => post("/v1/topic/remove", json!({"address":address})),
    })
}

fn build_chat(cmd: &ChatCmd) -> Result<Request> {
    Ok(match cmd {
        ChatCmd::Create {
            address,
            name,
            from,
            addresses,
        } => {
            let primary = address
                .parse::<cog_core::TopicAddress>()
                .map_err(|error| anyhow::anyhow!("invalid Topic Address: {error}"))?;
            let mut bindings = vec![primary.clone()];
            for address in addresses {
                bindings.push(
                    address
                        .parse::<cog_core::TopicAddress>()
                        .map_err(|error| anyhow::anyhow!("invalid Topic Address: {error}"))?,
                );
            }
            post(
                "/v1/chat/create",
                json!({
                    "name":name.as_deref().unwrap_or_else(|| primary.leaf_key()),
                    "from":from,
                    "addresses":bindings,
                }),
            )
        }
        ChatCmd::Join { chat, address } => {
            post("/v1/chat/join", json!({"chat":chat,"address":address}))
        }
        ChatCmd::Leave { chat, address } => {
            post("/v1/chat/leave", json!({"chat":chat,"address":address}))
        }
        ChatCmd::Members { chat } => get(format!("/v1/chat/{}/members", encode_path_segment(chat))),
        ChatCmd::Send {
            chat,
            from,
            content,
            references,
        } => post(
            "/v1/chat/send",
            json!({"chat":chat,"from":from,
                "content":resolve_json_input(content)?,
                "references":parse_references(references)?}),
        ),
        ChatCmd::Get { chat } => get(format!("/v1/chat/{}", encode_path_segment(chat))),
        ChatCmd::History { chat, since, limit } => get(format!(
            "/v1/chat/{}/history{}",
            encode_path_segment(chat),
            feed_query(since, limit)
        )),
    })
}

fn build_object(cmd: &ObjectCmd) -> Request {
    match cmd {
        ObjectCmd::Get { kind, id } => get(format!(
            "/v1/object/{}/{}",
            encode_path_segment(kind),
            encode_path_segment(id)
        )),
    }
}

fn parse_references(references: &[String]) -> Result<Vec<Value>> {
    references
        .iter()
        .map(|reference| {
            let (kind, id) = reference
                .split_once(':')
                .filter(|(kind, id)| !kind.is_empty() && !id.is_empty())
                .with_context(|| {
                    format!("invalid object reference {reference:?}; expected kind:id")
                })?;
            Ok(json!({"kind":kind,"id":id}))
        })
        .collect()
}

fn feed_query(since: &Option<i64>, limit: &Option<i64>) -> String {
    let mut parts = Vec::new();
    if let Some(since) = since {
        parts.push(format!("since={since}"));
    }
    if let Some(limit) = limit {
        parts.push(format!("limit={limit}"));
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!("?{}", parts.join("&"))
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

/// Whether a command streams Server-Sent Events instead of reading one response
/// body: `graph watch`, or a `graph log`/`node log` with `--follow`.
fn is_stream(command: &Command) -> bool {
    matches!(
        command,
        Command::Events { follow: true, .. }
            | Command::Graph {
                cmd: GraphCmd::Watch { .. }
            }
            | Command::Graph {
                cmd: GraphCmd::Log { follow: true, .. }
            }
            | Command::Node {
                cmd: NodeCmd::Log { follow: true, .. }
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
    let object = value.as_object().context("response is not a JSON object")?;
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

fn encode_path_segment(value: &str) -> String {
    const SET: &percent_encoding::AsciiSet = &percent_encoding::CONTROLS
        .add(b'/')
        .add(b'?')
        .add(b'#')
        .add(b'%');
    percent_encoding::utf8_percent_encode(value, SET).to_string()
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

/// A connection failure with its complete source chain. The chain matters for
/// agent sandboxes: reqwest's top-level message often says only that sending the
/// request failed, while the source distinguishes connection refusal, DNS, and
/// a denied loopback/network permission.
fn connection_failure_message(url: &str, error: &(dyn std::error::Error + 'static)) -> String {
    let mut causes = Vec::new();
    let mut current = Some(error);
    while let Some(cause) = current {
        causes.push(cause.to_string());
        current = cause.source();
    }
    format!(
        "no cog server reachable at {url}: {}\n\
         hint: verify cogd is running and the address is correct; sandboxed agents may need \
         loopback/network permission",
        causes.join(": ")
    )
}

fn report_connection_failure(url: &str, error: &reqwest::Error) {
    eprintln!("{}", connection_failure_message(url, error));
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
    let stream = is_stream(&cli.command);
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

    // An SSE stream (watch, or a --follow log) is long-lived; it must never
    // carry a read timeout.
    if stream {
        return stream_sse(builder, &url);
    }

    // A `--wait` long-poll must not be cut off by the client's timeout before
    // the server's own deadline.
    if let Some(timeout) = claim_next_timeout(claim_next_wait(&cli.command)) {
        builder = builder.timeout(timeout);
    }

    let resp = match builder.send() {
        Ok(resp) => resp,
        Err(error) => {
            report_connection_failure(&url, &error);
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

/// Connect an SSE request (`graph watch` or a `--follow` log) and print each
/// `data:` payload to stdout as it arrives, one JSON object per line, until the
/// connection closes or the process is interrupted. Comment (`:`) and blank
/// lines are ignored.
fn stream_sse(builder: reqwest::blocking::RequestBuilder, url: &str) -> Result<i32> {
    let resp = match builder.send() {
        Ok(resp) => resp,
        Err(error) => {
            report_connection_failure(url, &error);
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
    fn parse_config_tolerates_server_note_topic_settings() {
        assert_eq!(
            parse_config(include_str!("../../../.cog.config")).unwrap(),
            FileConfig::default()
        );
    }

    #[test]
    fn url_precedence_flag_over_config() {
        let cfg = FileConfig {
            url: Some("http://config".into()),
            ..Default::default()
        };
        assert_eq!(resolve_url(Some("http://flag".into()), &cfg), "http://flag");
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
            "cog",
            "node",
            "add",
            "g1",
            "--name",
            "step one",
            "--content",
            "{\"x\":true}",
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

    #[test]
    fn maps_agent_address_commands() {
        let register = req_of(&[
            "cog",
            "address",
            "register",
            "--name",
            "worker",
            "--provider",
            "codex",
            "--session",
            "thread-1",
            "--cwd",
            "/repo",
        ]);
        assert_eq!(register.path, "/v1/address/register");
        assert_eq!(
            register.body.unwrap(),
            json!({"name":"worker","provider":"codex","session":"thread-1","cwd":"/repo"})
        );
        assert_eq!(req_of(&["cog", "address", "list"]).path, "/v1/addresses");
        assert_eq!(
            req_of(&["cog", "address", "get", "a1"]).path,
            "/v1/address/a1"
        );
        assert_eq!(
            req_of(&["cog", "address", "delivery-status", "a1"]).path,
            "/v1/address/a1/delivery-status"
        );
        assert_eq!(
            req_of(&["cog", "address", "skip-delivery", "a1", "9"])
                .body
                .unwrap(),
            json!({"id":"a1","event_id":9})
        );
    }

    #[test]
    fn maps_mail_and_object_commands() {
        let create = req_of(&[
            "cog",
            "mail",
            "create",
            "--name",
            "coordination",
            "--from",
            "a1",
            "--to",
            "a2",
            "--to",
            "a3",
            "--content",
            "{\"body\":1}",
            "--ref",
            "graph:g1",
            "--ref",
            "mail:m0",
        ]);
        assert_eq!(create.path, "/v1/mail/create");
        assert_eq!(
            create.body.unwrap(),
            json!({"name":"coordination","from":"a1","to":["a2","a3"],
                "content":{"body":1},"references":[{"kind":"graph","id":"g1"},
                {"kind":"mail","id":"m0"}]})
        );
        let add = req_of(&[
            "cog",
            "mail",
            "add-entry",
            "m1",
            "--from",
            "a2",
            "--content",
            "{}",
        ]);
        assert_eq!(add.path, "/v1/mail/add-entry");
        assert_eq!(
            add.body.unwrap(),
            json!({"mail":"m1","from":"a2","content":{},"references":[]})
        );
        assert_eq!(req_of(&["cog", "mail", "list"]).path, "/v1/mails");
        assert_eq!(req_of(&["cog", "mail", "get", "m1"]).path, "/v1/mail/m1");
        assert_eq!(
            req_of(&["cog", "mail", "inbox", "a1", "--since", "4", "--limit", "5"]).path,
            "/v1/mail/inbox/a1?since=4&limit=5"
        );
        assert_eq!(
            req_of(&["cog", "mail", "bulletins", "--limit", "2"]).path,
            "/v1/mail/bulletins?limit=2"
        );
        assert_eq!(
            req_of(&["cog", "object", "get", "mail_entry", "e1"]).path,
            "/v1/object/mail_entry/e1"
        );
    }

    #[test]
    fn maps_topic_and_chat_commands_with_encoded_locators() {
        let graph = req_of(&[
            "cog",
            "graph",
            "create",
            "plan",
            "--topic",
            "project23/migrations::plan",
            "--topic",
            "all-migrations::plan",
        ]);
        assert_eq!(
            graph.body.unwrap()["topics"],
            json!(["project23/migrations::plan", "all-migrations::plan"])
        );
        assert_eq!(
            req_of(&["cog", "graph", "get", "project23/migrations::plan"]).path,
            "/v1/graph/project23%2Fmigrations::plan"
        );
        assert_eq!(
            req_of(&["cog", "graph", "get", "%project23/migrations::plan"]).path,
            "/v1/graph/%25project23%2Fmigrations::plan"
        );

        let bind = req_of(&["cog", "topic", "bind", "project23::plan", "--graph", "g1"]);
        assert_eq!(bind.path, "/v1/topic/bind");
        assert_eq!(
            bind.body.unwrap(),
            json!({"address":"project23::plan","kind":"graph","object":"g1"})
        );
        assert_eq!(
            req_of(&[
                "cog",
                "topic",
                "list",
                "project23/migrations",
                "--kind",
                "chat",
                "--limit",
                "5"
            ])
            .path,
            "/v1/topics?prefix=project23%2Fmigrations&kind=chat&limit=5"
        );
        assert_eq!(
            req_of(&["cog", "topic", "list", "", "--limit", "5"]).path,
            "/v1/topics?prefix=&limit=5"
        );
        assert_eq!(
            req_of(&["cog", "topic", "list", "%project23/migrations"]).path,
            "/v1/topics?prefix=%25project23%2Fmigrations"
        );

        let create = req_of(&[
            "cog",
            "chat",
            "create",
            "project23::team",
            "--name",
            "team",
            "--from",
            "a1",
            "--address",
            "all-teams::project23",
        ]);
        assert_eq!(create.path, "/v1/chat/create");
        assert_eq!(
            create.body.unwrap(),
            json!({"name":"team","from":"a1","addresses":[
                "project23::team", "all-teams::project23"
            ]})
        );
        let default_name = req_of(&[
            "cog",
            "chat",
            "create",
            "project23/migrations::handoff",
            "--from",
            "a1",
        ]);
        assert_eq!(default_name.body.unwrap()["name"], "handoff");
        let marked = req_of(&[
            "cog",
            "chat",
            "create",
            "%project23::marked-chat",
            "--from",
            "a1",
        ]);
        assert_eq!(
            marked.body.unwrap()["addresses"],
            json!(["project23::marked-chat"])
        );
        let send = req_of(&[
            "cog",
            "chat",
            "send",
            "project23::team",
            "--from",
            "a1",
            "--content",
            "{}",
            "--ref",
            "graph:project23/migrations::plan",
        ]);
        assert_eq!(send.path, "/v1/chat/send");
        assert_eq!(
            send.body.unwrap()["references"][0],
            json!({"kind":"graph","id":"project23/migrations::plan"})
        );
        assert_eq!(
            req_of(&[
                "cog",
                "chat",
                "history",
                "project23/migrations::team",
                "--since",
                "7"
            ])
            .path,
            "/v1/chat/project23%2Fmigrations::team/history?since=7"
        );
        assert_eq!(
            req_of(&["cog", "chat", "members", "project23::team"]).path,
            "/v1/chat/project23::team/members"
        );
    }

    #[test]
    fn maps_bulletin_convenience_commands() {
        let create = req_of(&[
            "cog",
            "bulletin",
            "create",
            "project23/migrations::codex-handoff-17",
            "--from",
            "a1",
            "--content",
            "{\"body\":\"ready\"}",
            "--ref",
            "graph:project23/migrations::plan",
        ]);
        assert_eq!(create.path, "/v1/mail/create");
        assert_eq!(
            create.body.unwrap(),
            json!({
                "name":"codex-handoff-17",
                "from":"a1",
                "to":[],
                "content":{"body":"ready"},
                "references":[{"kind":"graph","id":"project23/migrations::plan"}],
                "topics":["project23/migrations::codex-handoff-17"]
            })
        );

        let named = req_of(&[
            "cog",
            "bulletin",
            "create",
            "project23::status",
            "--name",
            "Deployment status",
            "--from",
            "a1",
            "--content",
            "{}",
        ]);
        assert_eq!(named.body.unwrap()["name"], "Deployment status");
        assert_eq!(
            req_of(&[
                "cog",
                "bulletin",
                "get",
                "project23/migrations::codex-handoff-17"
            ])
            .path,
            "/v1/mail/project23%2Fmigrations::codex-handoff-17"
        );
        assert_eq!(
            req_of(&[
                "cog",
                "bulletin",
                "add-entry",
                "project23::status",
                "--from",
                "a1",
                "--content",
                "{\"state\":\"done\"}"
            ])
            .body
            .unwrap(),
            json!({"mail":"project23::status","from":"a1",
                "content":{"state":"done"},"references":[]})
        );
    }

    #[test]
    fn bulletin_create_rejects_an_invalid_topic_address() {
        let cli = Cli::try_parse_from([
            "cog",
            "bulletin",
            "create",
            "Not/A/Topic",
            "--from",
            "a1",
            "--content",
            "{}",
        ])
        .unwrap();
        assert!(build_request(&cli.command).is_err());
    }

    #[test]
    fn chat_create_rejects_an_invalid_topic_address() {
        let cli =
            Cli::try_parse_from(["cog", "chat", "create", "Not/A/Topic", "--from", "a1"]).unwrap();
        assert!(build_request(&cli.command).is_err());
    }

    #[test]
    fn topic_bind_requires_exactly_one_target() {
        let missing = Cli::try_parse_from(["cog", "topic", "bind", "project23::plan"]).unwrap();
        assert!(build_request(&missing.command).is_err());
        let multiple = Cli::try_parse_from([
            "cog",
            "topic",
            "bind",
            "project23::plan",
            "--graph",
            "g1",
            "--bulletin",
            "m1",
        ])
        .unwrap();
        assert!(build_request(&multiple.command).is_err());
    }

    #[test]
    fn malformed_object_reference_is_rejected_client_side() {
        let cli = Cli::try_parse_from([
            "cog",
            "mail",
            "create",
            "--name",
            "m",
            "--from",
            "a",
            "--content",
            "{}",
            "--ref",
            "missing-colon",
        ])
        .unwrap();
        assert!(build_request(&cli.command).is_err());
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
        assert_eq!(
            r.body.unwrap(),
            json!({ "node": "n1", "resolution": "done" })
        );
    }

    #[test]
    fn maps_node_close_with_output() {
        let r = req_of(&[
            "cog",
            "node",
            "close",
            "n1",
            "--resolution",
            "done",
            "--output",
            "{\"y\":2}",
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
        assert_eq!(
            req_of(&["cog", "node", "log", "n1"]).path,
            "/v1/node/n1/log"
        );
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
            "cog",
            "node",
            "claim-next",
            "g1",
            "--wait",
            "30",
            "--with-inputs",
        ]);
        assert_eq!(both.path, "/v1/node/claim-next?wait=30&with_inputs=true");
        assert_eq!(both.body.unwrap(), json!({ "graph": "g1" }));
    }

    #[test]
    fn maps_node_add_note() {
        let r = req_of(&[
            "cog",
            "node",
            "add-note",
            "n1",
            "--topic",
            "deviation",
            "--data",
            "{\"why\":\"x\"}",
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
            "cog",
            "graph",
            "add-note",
            "g1",
            "--topic",
            "decision",
            "--data",
            "{\"why\":\"x\"}",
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

        let grouped = req_of(&["cog", "graph", "read-node-notes", "g1", "--topic", "a&b"]);
        assert_eq!(grouped.method, Method::Get);
        assert_eq!(grouped.path, "/v1/graph/g1/node-notes?topic=a%26b");
    }

    #[test]
    fn maps_edge_add() {
        let r = req_of(&["cog", "edge", "add", "g1", "a", "b"]);
        assert_eq!(r.method, Method::Post);
        assert_eq!(r.path, "/v1/edge/add");
        assert_eq!(
            r.body.unwrap(),
            json!({ "graph": "g1", "from": "a", "to": "b" })
        );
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
    fn maps_config_valid_topics() {
        let r = req_of(&["cog", "config", "valid-topics"]);
        assert_eq!(r.method, Method::Get);
        assert_eq!(r.path, "/v1/config/valid-topics");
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
    fn installation_event_flags_map_to_query_params() {
        let request = req_of(&[
            "cog",
            "events",
            "--since",
            "32",
            "--limit",
            "10",
            "--kind",
            "chat_entry_sent",
            "--entity-kind",
            "chat",
            "--topic",
            "%projects/cog",
            "--address",
            "1et",
            "--follow",
        ]);
        assert_eq!(request.method, Method::Get);
        assert_eq!(
            request.path,
            "/v1/events?since=32&limit=10&kind=chat%5Fentry%5Fsent&entity_kind=chat&topic=%25projects%2Fcog&address=1et&follow=true"
        );
        assert_eq!(request.body, None);
    }

    #[test]
    fn stream_commands_are_detected() {
        let watch = Cli::try_parse_from(["cog", "graph", "watch", "g1"]).unwrap();
        assert!(is_stream(&watch.command));
        // A --follow log streams; a plain log does not.
        let follow = Cli::try_parse_from(["cog", "graph", "log", "g1", "--follow"]).unwrap();
        assert!(is_stream(&follow.command));
        let nfollow = Cli::try_parse_from(["cog", "node", "log", "n1", "--follow"]).unwrap();
        assert!(is_stream(&nfollow.command));
        let events = Cli::try_parse_from(["cog", "events", "--follow"]).unwrap();
        assert!(is_stream(&events.command));
        let events_plain = Cli::try_parse_from(["cog", "events"]).unwrap();
        assert!(!is_stream(&events_plain.command));
        let plain = Cli::try_parse_from(["cog", "graph", "log", "g1"]).unwrap();
        assert!(!is_stream(&plain.command));
        let get = Cli::try_parse_from(["cog", "graph", "get", "g1"]).unwrap();
        assert!(!is_stream(&get.command));
    }

    #[test]
    fn log_flags_map_to_query_params() {
        // Plain log: no query string.
        assert_eq!(
            req_of(&["cog", "graph", "log", "g1"]).path,
            "/v1/graph/g1/log"
        );
        // Filters compose; kind repeats; follow is included.
        assert_eq!(
            req_of(&[
                "cog",
                "graph",
                "log",
                "g1",
                "--since",
                "3",
                "--limit",
                "5",
                "--kind",
                "note",
                "--kind",
                "heartbeat",
                "--follow"
            ])
            .path,
            "/v1/graph/g1/log?since=3&limit=5&kind=note&kind=heartbeat&follow=true"
        );
        assert_eq!(
            req_of(&["cog", "node", "log", "n1", "--since", "1"]).path,
            "/v1/node/n1/log?since=1"
        );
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
    fn connection_failure_includes_cause_and_permission_hint() {
        let error = std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "loopback access denied by sandbox",
        );
        let message = connection_failure_message("http://127.0.0.1:7666", &error);

        assert!(message.contains("no cog server reachable at http://127.0.0.1:7666"));
        assert!(message.contains("loopback access denied by sandbox"));
        assert!(message.contains("sandboxed agents may need loopback/network permission"));
    }

    #[test]
    fn mutations_carry_actor_reads_do_not() {
        assert!(
            req_of(&["cog", "node", "remove", "n1"])
                .method
                .is_mutation()
        );
        assert!(!req_of(&["cog", "graph", "list"]).method.is_mutation());
    }
}
