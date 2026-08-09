//! `cogd` HTTP server. See docs/specs/spec-server.md.
//!
//! One [`cog_store::Store`] sits behind a mutex and is exposed as an
//! RPC-over-HTTP API under `/v1`: mutations are `POST /v1/{noun}/{verb}` with a
//! JSON body, reads are `GET`. The mutating actor arrives in `X-Cog-Actor`.
//! Errors use a single envelope; the store's `Error` variants map to the codes
//! and statuses in spec-server.
//!
//! Concurrency: the store is `Arc<Mutex<Store>>`. Handlers lock it, run the one
//! blocking rusqlite call, and drop the guard before building the response — the
//! guard never spans an `.await`. `cogd` serves on a multi-thread runtime, so a
//! request that waits on the store lock parks its worker thread only briefly.

use std::sync::{Arc, Mutex};

use axum::{
    body::Bytes,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{
        sse::{Event, KeepAlive, Sse},
        IntoResponse, Response,
    },
    routing::{get, post},
    Json, Router,
};
use cog_core::{HashId, Status};
use cog_store::{Error, Store};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{json, Value};

/// The shared store handle every handler locks.
pub type SharedStore = Arc<Mutex<Store>>;

/// Axum state: the shared store plus a wakeup signal. Long-polling `claim-next`
/// waiters park on `ready`; every mutation that can change the ready set calls
/// [`tokio::sync::Notify::notify_waiters`] so those waiters re-attempt promptly.
#[derive(Clone)]
struct AppState {
    store: SharedStore,
    ready: Arc<tokio::sync::Notify>,
}

type ApiResult = Result<Response, ApiError>;

/// Build the router over a shared store. Kept separate from serving so tests can
/// drive it without opening a database on disk.
pub fn build_app(store: SharedStore) -> Router {
    let state = AppState {
        store,
        ready: Arc::new(tokio::sync::Notify::new()),
    };
    Router::new()
        // Mutations.
        .route("/v1/graph/create", post(graph_create))
        .route("/v1/graph/edit", post(graph_edit))
        .route("/v1/graph/seal", post(graph_seal))
        .route("/v1/graph/unseal", post(graph_unseal))
        .route("/v1/graph/prototype", post(graph_prototype))
        .route("/v1/graph/unprototype", post(graph_unprototype))
        .route("/v1/graph/clone", post(graph_clone))
        .route("/v1/graph/import", post(graph_import))
        .route("/v1/graph/add-note", post(graph_add_note))
        .route("/v1/node/add", post(node_add))
        .route("/v1/node/claim-next", post(node_claim_next))
        .route("/v1/node/edit", post(node_edit))
        .route("/v1/node/remove", post(node_remove))
        .route("/v1/node/claim", post(node_claim))
        .route("/v1/node/release", post(node_release))
        .route("/v1/node/reopen", post(node_reopen))
        .route("/v1/node/close", post(node_close))
        .route("/v1/node/add-note", post(node_add_note))
        .route("/v1/node/heartbeat", post(node_heartbeat))
        .route("/v1/graph/reclaim-stale", post(graph_reclaim_stale))
        .route("/v1/admin/checkpoint", post(admin_checkpoint))
        .route("/v1/edge/add", post(edge_add))
        .route("/v1/edge/remove", post(edge_remove))
        // Reads.
        .route("/v1/graphs", get(graphs))
        .route("/v1/graph/:id", get(graph_get))
        .route("/v1/graph/:id/status", get(graph_status))
        .route("/v1/graph/:id/ready", get(graph_ready))
        .route("/v1/graph/:id/islands", get(graph_islands))
        .route("/v1/graph/:id/nodes", get(graph_nodes))
        .route("/v1/graph/:id/edges", get(graph_edges))
        .route("/v1/graph/:id/log", get(graph_log))
        .route("/v1/graph/:id/notes", get(graph_notes))
        .route("/v1/graph/:id/node-notes", get(graph_node_notes))
        .route("/v1/graph/:id/render", get(graph_render))
        .route("/v1/node/:id", get(node_get))
        .route("/v1/node/:id/inputs", get(node_inputs))
        .route("/v1/node/:id/log", get(node_log))
        .route("/v1/node/:id/notes", get(node_notes))
        .route("/v1/graph/:id/events", get(graph_events))
        .route("/v1/health", get(health))
        // A panicking handler becomes a 500 instead of dropping the connection.
        .layer(tower_http::catch_panic::CatchPanicLayer::new())
        .with_state(state)
}

/// Serve the API on `listener` until the process is killed.
pub async fn serve(
    listener: tokio::net::TcpListener,
    state: SharedStore,
) -> std::io::Result<()> {
    axum::serve(listener, build_app(state)).await
}

// --- Error envelope -------------------------------------------------------

/// Anything a handler can fail with. Rendered as `{"error":{"code","message"}}`
/// with the status from spec-server's map.
enum ApiError {
    /// A store operation failed; the variant selects the code and status.
    Store(Error),
    /// The request body was missing or could not be deserialized.
    BadRequest(String),
    /// A mutation arrived without a usable `X-Cog-Actor` header.
    ActorRequired,
}

impl From<Error> for ApiError {
    fn from(e: Error) -> Self {
        ApiError::Store(e)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, code, message) = match self {
            ApiError::ActorRequired => (
                StatusCode::BAD_REQUEST,
                "actor_required",
                "the X-Cog-Actor header is required on mutations".to_string(),
            ),
            ApiError::BadRequest(msg) => (StatusCode::BAD_REQUEST, "bad_request", msg),
            ApiError::Store(e) => {
                let status = match e {
                    Error::NotFound(_) => StatusCode::NOT_FOUND,
                    Error::Conflict(_) | Error::Sealed | Error::ClaimedRemoval => {
                        StatusCode::CONFLICT
                    }
                    Error::Cycle | Error::CrossGraph => StatusCode::UNPROCESSABLE_ENTITY,
                    Error::InvalidTopic(_) => StatusCode::BAD_REQUEST,
                    Error::IdExhausted | Error::Sqlite(_) | Error::Json(_) => {
                        StatusCode::INTERNAL_SERVER_ERROR
                    }
                };
                (status, store_code(&e), e.to_string())
            }
        };
        let body = Json(json!({"error": {"code": code, "message": message}}));
        (status, body).into_response()
    }
}

/// The snake_case code for each store `Error` variant.
fn store_code(e: &Error) -> &'static str {
    match e {
        Error::Sqlite(_) => "sqlite",
        Error::Json(_) => "json",
        Error::NotFound(_) => "not_found",
        Error::Conflict(_) => "conflict",
        Error::Cycle => "cycle",
        Error::Sealed => "sealed",
        Error::ClaimedRemoval => "claimed_removal",
        Error::CrossGraph => "cross_graph",
        Error::InvalidTopic(_) => "invalid_topic",
        Error::IdExhausted => "id_exhausted",
    }
}

// --- Helpers --------------------------------------------------------------

/// The mutating actor, or [`ApiError::ActorRequired`] when the header is absent
/// or empty.
fn actor(headers: &HeaderMap) -> Result<String, ApiError> {
    let value = headers.get("x-cog-actor").ok_or(ApiError::ActorRequired)?;
    let actor = value.to_str().map_err(|_| ApiError::ActorRequired)?;
    if actor.is_empty() {
        return Err(ApiError::ActorRequired);
    }
    Ok(actor.to_string())
}

/// Deserialize a request body, mapping any failure to `bad_request`.
fn parse<T: DeserializeOwned>(body: &Bytes) -> Result<T, ApiError> {
    serde_json::from_slice(body).map_err(|e| ApiError::BadRequest(e.to_string()))
}

/// Lock the store. If a prior handler panicked mid-operation the mutex is
/// poisoned; recover the guard rather than propagating the panic, so one bad
/// request cannot brick every later one. The panicking request itself is turned
/// into a 500 by the catch-panic layer.
fn lock(state: &AppState) -> std::sync::MutexGuard<'_, Store> {
    state.store.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The bare `{"ok":true}` body the non-creating mutations return.
fn ok() -> Response {
    Json(json!({"ok": true})).into_response()
}

/// Like [`ok`], but first wakes any long-polling `claim-next` waiters, since the
/// mutation may have changed the ready set.
fn ok_notify(state: &AppState) -> Response {
    state.ready.notify_waiters();
    ok()
}

/// The `[{node, name, output}]` JSON array of a node's inputs (spec-io). Locks
/// the store to read and drops the guard before returning.
fn inputs_json(state: &AppState, node: &HashId) -> Result<Value, ApiError> {
    let inputs = lock(state).inputs(node)?;
    let arr: Vec<Value> = inputs
        .into_iter()
        .map(|(id, name, output)| json!({"node": id.as_str(), "name": name, "output": output}))
        .collect();
    Ok(Value::Array(arr))
}

/// The `claim-next` response for a freshly-claimed node: the bare node by
/// default, or `{node, inputs}` when the caller passed `?with_inputs=true`.
fn claim_next_response(state: &AppState, node: cog_core::Node, with_inputs: bool) -> ApiResult {
    if !with_inputs {
        return Ok(Json(node).into_response());
    }
    let inputs = inputs_json(state, &node.id)?;
    Ok(Json(json!({"node": node, "inputs": inputs})).into_response())
}

// --- Request bodies -------------------------------------------------------

#[derive(Deserialize)]
struct GraphCreate {
    name: String,
    description: String,
    #[serde(default)]
    omega_content: Option<Value>,
}

#[derive(Deserialize)]
struct GraphEdit {
    id: HashId,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    description: Option<String>,
}

#[derive(Deserialize)]
struct GraphRef {
    id: HashId,
}

#[derive(Deserialize)]
struct GraphClone {
    source: HashId,
    target: HashId,
}

#[derive(Deserialize)]
struct NodeAdd {
    graph: HashId,
    name: String,
    content: Value,
}

#[derive(Deserialize)]
struct GraphRefBody {
    graph: HashId,
}

#[derive(Deserialize)]
struct GraphImport {
    name: String,
    description: String,
    #[serde(default)]
    omega_content: Option<Value>,
    nodes: Vec<ImportNode>,
    edges: Vec<ImportEdge>,
}

#[derive(Deserialize)]
struct ImportNode {
    name: String,
    content: Value,
}

#[derive(Deserialize)]
struct ImportEdge {
    from: String,
    to: String,
}

#[derive(Deserialize)]
struct NodeEdit {
    node: HashId,
    content: Value,
}

#[derive(Deserialize)]
struct NodeRef {
    node: HashId,
}

#[derive(Deserialize)]
struct NodeClose {
    node: HashId,
    resolution: Status,
    #[serde(default)]
    output: Option<Value>,
}

#[derive(Deserialize)]
struct NodeAddNote {
    node: HashId,
    topic: String,
    data: Value,
}

#[derive(Deserialize)]
struct GraphAddNote {
    graph: HashId,
    topic: String,
    data: Value,
}

#[derive(Deserialize)]
struct EdgeRef {
    graph: HashId,
    from: HashId,
    to: HashId,
}

#[derive(Deserialize, Default)]
struct NodesQuery {
    #[serde(default)]
    include_tombstoned: bool,
}

#[derive(Deserialize, Default)]
struct GraphsQuery {
    #[serde(default)]
    prototype: bool,
}

/// Upper bound on a long-poll `claim-next`, so a client cannot pin a worker
/// thread indefinitely.
const CLAIM_WAIT_CAP_SECS: f64 = 300.0;

#[derive(Deserialize, Default)]
struct ClaimNextQuery {
    #[serde(default)]
    wait: Option<f64>,
    #[serde(default)]
    with_inputs: bool,
}

/// The optional `?topic=<t>` filter on the note reads. An absent or empty topic
/// means no filter.
#[derive(Deserialize, Default)]
struct NotesQuery {
    #[serde(default)]
    topic: Option<String>,
}

#[derive(Deserialize, Default)]
struct RenderQuery {
    #[serde(default)]
    mode: Option<String>,
}

// --- Mutations ------------------------------------------------------------

async fn graph_create(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> ApiResult {
    let actor = actor(&headers)?;
    let req: GraphCreate = parse(&body)?;
    let graph = lock(&state).create_graph(
        &actor,
        &req.name,
        &req.description,
        req.omega_content.as_ref(),
    )?;
    state.ready.notify_waiters();
    Ok(Json(graph).into_response())
}

async fn graph_edit(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> ApiResult {
    let actor = actor(&headers)?;
    let req: GraphEdit = parse(&body)?;
    lock(&state).edit_graph(&actor, &req.id, req.name.as_deref(), req.description.as_deref())?;
    Ok(ok_notify(&state))
}

async fn graph_seal(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> ApiResult {
    let actor = actor(&headers)?;
    let req: GraphRef = parse(&body)?;
    lock(&state).seal(&actor, &req.id)?;
    Ok(ok_notify(&state))
}

async fn graph_unseal(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> ApiResult {
    let actor = actor(&headers)?;
    let req: GraphRef = parse(&body)?;
    lock(&state).unseal(&actor, &req.id)?;
    Ok(ok_notify(&state))
}

async fn graph_prototype(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> ApiResult {
    let actor = actor(&headers)?;
    let req: GraphRef = parse(&body)?;
    lock(&state).mark_prototype(&actor, &req.id)?;
    Ok(ok_notify(&state))
}

async fn graph_unprototype(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> ApiResult {
    let actor = actor(&headers)?;
    let req: GraphRef = parse(&body)?;
    lock(&state).unmark_prototype(&actor, &req.id)?;
    Ok(ok_notify(&state))
}

async fn graph_clone(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> ApiResult {
    let actor = actor(&headers)?;
    let req: GraphClone = parse(&body)?;
    let mapping = lock(&state).clone(&actor, &req.source, &req.target)?;
    state.ready.notify_waiters();
    let map: serde_json::Map<String, Value> = mapping
        .into_iter()
        .map(|(src, new)| (src.as_str().to_string(), Value::from(new.as_str())))
        .collect();
    Ok(Json(Value::Object(map)).into_response())
}

async fn graph_add_note(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> ApiResult {
    let actor = actor(&headers)?;
    let req: GraphAddNote = parse(&body)?;
    let entry = lock(&state).add_graph_note(&actor, &req.graph, &req.topic, &req.data)?;
    Ok(Json(entry).into_response())
}

async fn node_add(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> ApiResult {
    let actor = actor(&headers)?;
    let req: NodeAdd = parse(&body)?;
    let node = lock(&state).add_node(&actor, &req.graph, &req.name, &req.content)?;
    state.ready.notify_waiters();
    Ok(Json(node).into_response())
}

async fn node_claim_next(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<ClaimNextQuery>,
    body: Bytes,
) -> ApiResult {
    let actor = actor(&headers)?;
    let req: GraphRefBody = parse(&body)?;

    // Attempt the claim once. A claim changes the ready set, so wake other
    // waiters. The store guard is dropped before we ever `.await` — and before
    // `claim_next_response` re-locks to read the node's inputs.
    let claimed = lock(&state).claim_next(&actor, &req.graph)?;
    if let Some(node) = claimed {
        state.ready.notify_waiters();
        return claim_next_response(&state, node, q.with_inputs);
    }

    // Without a positive `wait` the endpoint keeps its non-blocking contract.
    let wait = q.wait.unwrap_or(0.0);
    if !(wait > 0.0) {
        return Ok(StatusCode::NO_CONTENT.into_response());
    }

    // Long-poll: retry until a node is ready or the (capped) deadline passes.
    let wait = wait.min(CLAIM_WAIT_CAP_SECS);
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs_f64(wait);
    loop {
        // Subscribe before the claim attempt so a mutation between attempt and
        // await is not lost; the 250ms backstop covers the registration gap.
        let notified = state.ready.notified();
        let claimed = lock(&state).claim_next(&actor, &req.graph)?;
        if let Some(node) = claimed {
            state.ready.notify_waiters();
            return claim_next_response(&state, node, q.with_inputs);
        }
        let now = tokio::time::Instant::now();
        if now >= deadline {
            return Ok(StatusCode::NO_CONTENT.into_response());
        }
        let step = (deadline - now).min(std::time::Duration::from_millis(250));
        // Timeout errors are the backstop tick; either way, retry the claim.
        let _ = tokio::time::timeout(step, notified).await;
    }
}

async fn graph_import(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> ApiResult {
    let actor = actor(&headers)?;
    let req: GraphImport = parse(&body)?;
    let nodes: Vec<(String, Value)> = req
        .nodes
        .into_iter()
        .map(|n| (n.name, n.content))
        .collect();
    let edges: Vec<(String, String)> = req.edges.into_iter().map(|e| (e.from, e.to)).collect();
    let (graph, ids) = lock(&state).import_graph(
        &actor,
        &req.name,
        &req.description,
        req.omega_content.as_ref(),
        &nodes,
        &edges,
    )?;
    state.ready.notify_waiters();
    let ids: serde_json::Map<String, Value> = ids
        .into_iter()
        .map(|(name, id)| (name, Value::from(id.as_str())))
        .collect();
    Ok(Json(json!({"graph": graph, "ids": ids})).into_response())
}

async fn node_edit(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> ApiResult {
    let actor = actor(&headers)?;
    let req: NodeEdit = parse(&body)?;
    lock(&state).edit_content(&actor, &req.node, &req.content)?;
    Ok(ok_notify(&state))
}

async fn node_remove(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> ApiResult {
    let actor = actor(&headers)?;
    let req: NodeRef = parse(&body)?;
    lock(&state).tombstone_node(&actor, &req.node)?;
    Ok(ok_notify(&state))
}

async fn node_claim(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> ApiResult {
    let actor = actor(&headers)?;
    let req: NodeRef = parse(&body)?;
    lock(&state).claim(&actor, &req.node)?;
    Ok(ok_notify(&state))
}

async fn node_release(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> ApiResult {
    let actor = actor(&headers)?;
    let req: NodeRef = parse(&body)?;
    lock(&state).release(&actor, &req.node)?;
    Ok(ok_notify(&state))
}

async fn node_reopen(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> ApiResult {
    let actor = actor(&headers)?;
    let req: NodeRef = parse(&body)?;
    lock(&state).reopen(&actor, &req.node)?;
    Ok(ok_notify(&state))
}

async fn node_close(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> ApiResult {
    let actor = actor(&headers)?;
    let req: NodeClose = parse(&body)?;
    lock(&state).close(&actor, &req.node, req.resolution, req.output.as_ref())?;
    Ok(ok_notify(&state))
}

async fn node_add_note(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> ApiResult {
    let actor = actor(&headers)?;
    let req: NodeAddNote = parse(&body)?;
    let entry = lock(&state).add_note(&actor, &req.node, &req.topic, &req.data)?;
    Ok(Json(entry).into_response())
}

async fn edge_add(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> ApiResult {
    let actor = actor(&headers)?;
    let req: EdgeRef = parse(&body)?;
    lock(&state).add_edge(&actor, &req.graph, &req.from, &req.to)?;
    Ok(ok_notify(&state))
}

async fn edge_remove(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> ApiResult {
    let actor = actor(&headers)?;
    let req: EdgeRef = parse(&body)?;
    lock(&state).tombstone_edge(&actor, &req.graph, &req.from, &req.to)?;
    Ok(ok_notify(&state))
}

async fn node_heartbeat(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> ApiResult {
    let actor = actor(&headers)?;
    let req: NodeRef = parse(&body)?;
    lock(&state).heartbeat(&actor, &req.node)?;
    Ok(ok_notify(&state))
}

async fn graph_reclaim_stale(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> ApiResult {
    let actor = actor(&headers)?;
    let req: GraphRefBody = parse(&body)?;
    // A reclaim flips expired claims back to open, so it can grow the ready set.
    let reclaimed = lock(&state).reclaim_expired(&actor, &req.graph)?;
    state.ready.notify_waiters();
    Ok(Json(json!({"reclaimed": reclaimed})).into_response())
}

/// Checkpoint the WAL on demand. An admin op, not a graph mutation, so it needs
/// no `X-Cog-Actor`.
async fn admin_checkpoint(State(state): State<AppState>) -> ApiResult {
    lock(&state).checkpoint()?;
    Ok(ok())
}

// --- Reads ----------------------------------------------------------------

async fn graphs(State(state): State<AppState>, Query(q): Query<GraphsQuery>) -> ApiResult {
    let mut graphs = lock(&state).list_graphs()?;
    if q.prototype {
        graphs.retain(|g| g.prototype);
    }
    Ok(Json(graphs).into_response())
}

async fn graph_get(State(state): State<AppState>, Path(id): Path<String>) -> ApiResult {
    let graph = lock(&state)
        .get_graph(&HashId::from_stored(id))?
        .ok_or(Error::NotFound("graph"))?;
    Ok(Json(graph).into_response())
}

async fn graph_status(State(state): State<AppState>, Path(id): Path<String>) -> ApiResult {
    let state_ = lock(&state)
        .graph_state(&HashId::from_stored(id))?
        .ok_or(Error::NotFound("graph"))?;
    Ok(Json(state_).into_response())
}

async fn graph_ready(State(state): State<AppState>, Path(id): Path<String>) -> ApiResult {
    let ready = lock(&state).ready_set(&HashId::from_stored(id))?;
    Ok(Json(ready).into_response())
}

async fn graph_islands(State(state): State<AppState>, Path(id): Path<String>) -> ApiResult {
    let islands = lock(&state).islands(&HashId::from_stored(id))?;
    Ok(Json(islands).into_response())
}

async fn graph_nodes(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<NodesQuery>,
) -> ApiResult {
    let nodes = lock(&state).list_nodes(&HashId::from_stored(id), q.include_tombstoned)?;
    Ok(Json(nodes).into_response())
}

async fn graph_edges(State(state): State<AppState>, Path(id): Path<String>) -> ApiResult {
    let edges = lock(&state).list_edges(&HashId::from_stored(id))?;
    Ok(Json(edges).into_response())
}

async fn graph_log(State(state): State<AppState>, Path(id): Path<String>) -> ApiResult {
    let log = lock(&state).graph_log(&HashId::from_stored(id))?;
    Ok(Json(log).into_response())
}

/// Notes owned directly by a graph (spec-notes). Optional `?topic=<t>` filter;
/// an absent or empty topic means no filter. A read, so no actor.
async fn graph_notes(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<NotesQuery>,
) -> ApiResult {
    let topic = q.topic.as_deref().filter(|t| !t.is_empty());
    let notes = lock(&state).graph_notes(&HashId::from_stored(id), topic)?;
    Ok(Json(notes).into_response())
}

/// Notes owned by a graph's live nodes, grouped by node (spec-notes). Optional
/// `?topic=<t>` filter; an absent or empty topic means no filter.
async fn graph_node_notes(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<NotesQuery>,
) -> ApiResult {
    let topic = q.topic.as_deref().filter(|t| !t.is_empty());
    let groups = lock(&state).graph_node_notes(&HashId::from_stored(id), topic)?;
    Ok(Json(groups).into_response())
}

async fn graph_render(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<RenderQuery>,
) -> ApiResult {
    let mode_str = q.mode.as_deref().unwrap_or("ascii").to_string();
    let mode = cog_core::render::Mode::from_str(&mode_str)
        .ok_or_else(|| ApiError::BadRequest("unknown render mode".to_string()))?;
    let id = HashId::from_stored(id);
    let text = {
        let store = lock(&state);
        let graph = store.get_graph(&id)?.ok_or(Error::NotFound("graph"))?;
        let nodes = store.list_nodes(&id, false)?;
        let edges = store.list_edges(&id)?;
        cog_core::render::render(&graph, &nodes, &edges, mode)
    };
    Ok(Json(json!({"mode": mode_str, "text": text})).into_response())
}

async fn node_get(State(state): State<AppState>, Path(id): Path<String>) -> ApiResult {
    let node = lock(&state)
        .get_node(&HashId::from_stored(id))?
        .ok_or(Error::NotFound("node"))?;
    Ok(Json(node).into_response())
}

/// A node's inputs — its predecessors' `{node, name, output}` (spec-io). A read,
/// so no actor.
async fn node_inputs(State(state): State<AppState>, Path(id): Path<String>) -> ApiResult {
    let inputs = inputs_json(&state, &HashId::from_stored(id))?;
    Ok(Json(inputs).into_response())
}

async fn node_log(State(state): State<AppState>, Path(id): Path<String>) -> ApiResult {
    let log = lock(&state).node_log(&HashId::from_stored(id))?;
    Ok(Json(log).into_response())
}

/// A node's notes (spec-notes). Optional `?topic=<t>` filter; an absent or empty
/// topic means no filter. A read, so no actor.
async fn node_notes(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<NotesQuery>,
) -> ApiResult {
    let topic = q.topic.as_deref().filter(|t| !t.is_empty());
    let notes = lock(&state).node_notes(&HashId::from_stored(id), topic)?;
    Ok(Json(notes).into_response())
}

/// A read-only SSE stream of a graph's state (spec-ops watch). Emits the current
/// state on connect, then re-emits on every mutation (via the shared `Notify`).
/// Each event's JSON data is `{"status": <graph_state or null>, "ready": [ids]}`;
/// a missing graph yields `{"status": null, "ready": []}` rather than an error.
async fn graph_events(State(state): State<AppState>, Path(id): Path<String>) -> Response {
    let id = HashId::from_stored(id);
    let stream = async_stream::stream! {
        // The store guard is taken only inside `snapshot` and dropped before the
        // yield, so it never spans the `.await` on the next notification.
        yield Ok::<Event, std::convert::Infallible>(snapshot(&state, &id));
        loop {
            state.ready.notified().await;
            yield Ok(snapshot(&state, &id));
        }
    };
    Sse::new(stream)
        .keep_alive(KeepAlive::default())
        .into_response()
}

/// Read a graph's current `{status, ready}` snapshot as one SSE event. Locks the
/// store to read, then drops the guard before returning — the caller never holds
/// it across an `.await`.
fn snapshot(state: &AppState, id: &HashId) -> Event {
    let store = lock(state);
    let data = match store.graph_state(id) {
        Ok(Some(gs)) => {
            let ready = store.ready_set(id).unwrap_or_default();
            json!({"status": gs, "ready": ready})
        }
        // Unknown graph or a read error: report an empty, statusless snapshot
        // rather than panicking or dropping the connection.
        _ => json!({"status": null, "ready": []}),
    };
    // `data` is always a plain JSON value, so serialization cannot fail.
    Event::default().json_data(data).expect("snapshot serializes")
}

async fn health() -> Json<Value> {
    Json(json!({"status": "ok", "version": env!("CARGO_PKG_VERSION")}))
}
