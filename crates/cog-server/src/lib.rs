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

pub mod broker;
pub mod config;
pub mod provider;

use std::sync::{Arc, Mutex};

use axum::{
    Json, Router,
    body::Bytes,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{
        IntoResponse, Response,
        sse::{Event, KeepAlive, Sse},
    },
    routing::{get, post},
};
use cog_core::{
    HashId, InstallationEvent, LogEntry, ObjectReference, Provider, Status, TopicAddress,
    TopicPath, TopicTargetKind,
};
use cog_store::{Error, InstallationEventFilter, LogFilter, Store};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// The shared store handle every handler locks.
pub type SharedStore = Arc<Mutex<Store>>;

/// Axum state: the shared store plus a wakeup signal. Long-polling `claim-next`
/// waiters park on `ready`; every mutation that can change the ready set calls
/// [`tokio::sync::Notify::notify_waiters`] so those waiters re-attempt promptly.
#[derive(Clone)]
struct AppState {
    store: SharedStore,
    ready: Arc<tokio::sync::Notify>,
    mail_ready: Arc<tokio::sync::Notify>,
}

type ApiResult = Result<Response, ApiError>;

/// Build the router over a shared store. Kept separate from serving so tests can
/// drive it without opening a database on disk.
pub fn build_app(store: SharedStore) -> Router {
    build_app_with_mail_ready(store, Arc::new(tokio::sync::Notify::new()))
}

/// Build the router with the broker's wake signal, so accepted Mail and address
/// mutations prompt delivery without waiting for the periodic lease tick.
pub fn build_app_with_mail_ready(
    store: SharedStore,
    mail_ready: Arc<tokio::sync::Notify>,
) -> Router {
    let state = AppState {
        store,
        ready: Arc::new(tokio::sync::Notify::new()),
        mail_ready,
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
        .route("/v1/address/register", post(address_register))
        .route("/v1/address/retire", post(address_retire))
        .route("/v1/address/retry-delivery", post(address_retry_delivery))
        .route("/v1/address/skip-delivery", post(address_skip_delivery))
        .route("/v1/mail/create", post(mail_create))
        .route("/v1/mail/add-entry", post(mail_add_entry))
        .route("/v1/topic/bind", post(topic_bind))
        .route("/v1/topic/remove", post(topic_remove))
        .route("/v1/chat/create", post(chat_create))
        .route("/v1/chat/join", post(chat_join))
        .route("/v1/chat/leave", post(chat_leave))
        .route("/v1/chat/send", post(chat_send))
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
        .route("/v1/config/valid-topics", get(config_valid_topics))
        .route("/v1/addresses", get(addresses))
        .route("/v1/address/:id", get(address_get))
        .route(
            "/v1/address/:id/delivery-status",
            get(address_delivery_status),
        )
        .route("/v1/mails", get(mails))
        .route("/v1/mail/bulletins", get(mail_bulletins))
        .route("/v1/mail/inbox/:address", get(mail_inbox))
        .route("/v1/mail/:id", get(mail_get))
        .route("/v1/topic/resolve", get(topic_resolve))
        .route("/v1/topics", get(topics))
        .route("/v1/chat/:locator", get(chat_get))
        .route("/v1/chat/:locator/members", get(chat_members))
        .route("/v1/chat/:locator/history", get(chat_history))
        .route("/v1/object/:kind/:id", get(object_get))
        .route("/v1/events", get(installation_events))
        .route("/v1/health", get(health))
        // A panicking handler becomes a 500 instead of dropping the connection.
        .layer(tower_http::catch_panic::CatchPanicLayer::new())
        .with_state(state)
}

/// Serve the API on `listener` until the process is killed.
pub async fn serve(listener: tokio::net::TcpListener, state: SharedStore) -> std::io::Result<()> {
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
                    Error::Conflict(_)
                    | Error::Sealed
                    | Error::ClaimedRemoval
                    | Error::RetiredAddress
                    | Error::DeliveryBlocked(_) => StatusCode::CONFLICT,
                    Error::Cycle | Error::CrossGraph | Error::UnsupportedObjectKind(_) => {
                        StatusCode::UNPROCESSABLE_ENTITY
                    }
                    Error::InvalidTopic(_)
                    | Error::InvalidTopicAddress(_)
                    | Error::InvalidInput(_)
                    | Error::EntryTooLarge { .. } => StatusCode::BAD_REQUEST,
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
        Error::InvalidTopicAddress(_) => "invalid_topic_address",
        Error::RetiredAddress => "retired_address",
        Error::UnsupportedObjectKind(_) => "unsupported_object_kind",
        Error::EntryTooLarge { .. } => "entry_too_large",
        Error::DeliveryBlocked(_) => "delivery_blocked",
        Error::InvalidInput(_) => "invalid_input",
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
    state
        .store
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn resolve_target_locator(
    store: &Store,
    kind: TopicTargetKind,
    locator: &str,
) -> Result<HashId, Error> {
    match kind {
        TopicTargetKind::Graph => store.resolve_graph_locator(locator),
        TopicTargetKind::Bulletin => store.resolve_mail_locator(locator),
        TopicTargetKind::Chat => store.resolve_chat_locator(locator),
    }
}

/// Resolve Topic Address locators at the protocol boundary so durable object
/// references always retain stable object IDs.
fn resolve_reference_locators(
    store: &Store,
    references: &[ObjectReference],
) -> Result<Vec<ObjectReference>, Error> {
    references
        .iter()
        .map(|reference| {
            let id = match reference.kind.as_str() {
                "graph" => store.resolve_graph_locator(reference.id.as_str())?,
                "mail" => store.resolve_mail_locator(reference.id.as_str())?,
                "chat" => store.resolve_chat_locator(reference.id.as_str())?,
                _ => reference.id.clone(),
            };
            Ok(ObjectReference {
                kind: reference.kind.clone(),
                id,
            })
        })
        .collect()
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
    #[serde(default)]
    topics: Vec<TopicAddress>,
}

#[derive(Deserialize)]
struct GraphEdit {
    id: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    description: Option<String>,
}

#[derive(Deserialize)]
struct GraphRef {
    id: String,
}

#[derive(Deserialize)]
struct GraphClone {
    source: String,
    target: String,
}

#[derive(Deserialize)]
struct NodeAdd {
    graph: String,
    name: String,
    content: Value,
}

#[derive(Deserialize)]
struct GraphRefBody {
    graph: String,
}

#[derive(Deserialize)]
struct GraphImport {
    name: String,
    description: String,
    #[serde(default)]
    omega_content: Option<Value>,
    nodes: Vec<ImportNode>,
    edges: Vec<ImportEdge>,
    #[serde(default)]
    topics: Vec<TopicAddress>,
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
    graph: String,
    topic: String,
    data: Value,
}

#[derive(Deserialize)]
struct EdgeRef {
    graph: String,
    from: HashId,
    to: HashId,
}

#[derive(Deserialize)]
struct AddressRegister {
    name: String,
    provider: Provider,
    session: String,
    cwd: String,
}

#[derive(Deserialize)]
struct AddressRetire {
    id: HashId,
    #[serde(default = "default_retire_reason")]
    reason: String,
}

fn default_retire_reason() -> String {
    "operator requested".to_owned()
}

#[derive(Deserialize)]
struct AddressRef {
    id: HashId,
}

#[derive(Deserialize)]
struct AddressSkip {
    id: HashId,
    event_id: i64,
}

#[derive(Deserialize)]
struct MailCreate {
    name: String,
    from: HashId,
    #[serde(default)]
    to: Vec<HashId>,
    content: Value,
    #[serde(default)]
    references: Vec<ObjectReference>,
    #[serde(default)]
    topics: Vec<TopicAddress>,
}

#[derive(Deserialize)]
struct MailAddEntry {
    mail: String,
    from: HashId,
    content: Value,
    #[serde(default)]
    references: Vec<ObjectReference>,
}

#[derive(Deserialize)]
struct TopicBind {
    address: TopicAddress,
    kind: TopicTargetKind,
    object: String,
}

#[derive(Deserialize)]
struct TopicRemove {
    address: TopicAddress,
}

#[derive(Deserialize)]
struct ChatCreate {
    name: String,
    from: HashId,
    addresses: Vec<TopicAddress>,
}

#[derive(Deserialize)]
struct ChatMembershipMutation {
    chat: String,
    address: HashId,
}

#[derive(Deserialize)]
struct ChatSend {
    chat: String,
    from: HashId,
    content: Value,
    #[serde(default)]
    references: Vec<ObjectReference>,
}

#[derive(Deserialize, Default)]
struct MailFeedQuery {
    #[serde(default)]
    since: Option<i64>,
    #[serde(default)]
    limit: Option<i64>,
}

#[derive(Deserialize)]
struct TopicResolveQuery {
    address: TopicAddress,
}

#[derive(Deserialize)]
struct TopicsQuery {
    /// Empty or omitted means the root/list-all query. Non-empty values retain
    /// the normal validated TopicPath contract.
    #[serde(default, deserialize_with = "deserialize_list_prefix")]
    prefix: Option<TopicPath>,
    #[serde(default)]
    kind: Option<TopicTargetKind>,
    #[serde(default)]
    after: Option<TopicAddress>,
    #[serde(default)]
    limit: Option<i64>,
}

fn deserialize_list_prefix<'de, D>(deserializer: D) -> Result<Option<TopicPath>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw = String::deserialize(deserializer)?;
    if raw.is_empty() {
        return Ok(None);
    }
    raw.parse().map(Some).map_err(serde::de::Error::custom)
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
    let graph = lock(&state).create_graph_with_topics(
        &actor,
        &req.name,
        &req.description,
        req.omega_content.as_ref(),
        &req.topics,
    )?;
    state.ready.notify_waiters();
    Ok(Json(graph).into_response())
}

async fn graph_edit(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> ApiResult {
    let actor = actor(&headers)?;
    let req: GraphEdit = parse(&body)?;
    let mut store = lock(&state);
    let id = store.resolve_graph_locator(&req.id)?;
    store.edit_graph(&actor, &id, req.name.as_deref(), req.description.as_deref())?;
    Ok(ok_notify(&state))
}

async fn graph_seal(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> ApiResult {
    let actor = actor(&headers)?;
    let req: GraphRef = parse(&body)?;
    let mut store = lock(&state);
    let id = store.resolve_graph_locator(&req.id)?;
    store.seal(&actor, &id)?;
    Ok(ok_notify(&state))
}

async fn graph_unseal(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> ApiResult {
    let actor = actor(&headers)?;
    let req: GraphRef = parse(&body)?;
    let mut store = lock(&state);
    let id = store.resolve_graph_locator(&req.id)?;
    store.unseal(&actor, &id)?;
    Ok(ok_notify(&state))
}

async fn graph_prototype(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult {
    let actor = actor(&headers)?;
    let req: GraphRef = parse(&body)?;
    let mut store = lock(&state);
    let id = store.resolve_graph_locator(&req.id)?;
    store.mark_prototype(&actor, &id)?;
    Ok(ok_notify(&state))
}

async fn graph_unprototype(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult {
    let actor = actor(&headers)?;
    let req: GraphRef = parse(&body)?;
    let mut store = lock(&state);
    let id = store.resolve_graph_locator(&req.id)?;
    store.unmark_prototype(&actor, &id)?;
    Ok(ok_notify(&state))
}

async fn graph_clone(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> ApiResult {
    let actor = actor(&headers)?;
    let req: GraphClone = parse(&body)?;
    let mut store = lock(&state);
    let source = store.resolve_graph_locator(&req.source)?;
    let target = store.resolve_graph_locator(&req.target)?;
    let mapping = store.clone(&actor, &source, &target)?;
    state.ready.notify_waiters();
    let map: serde_json::Map<String, Value> = mapping
        .into_iter()
        .map(|(src, new)| (src.as_str().to_string(), Value::from(new.as_str())))
        .collect();
    Ok(Json(Value::Object(map)).into_response())
}

async fn graph_add_note(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult {
    let actor = actor(&headers)?;
    let req: GraphAddNote = parse(&body)?;
    let mut store = lock(&state);
    let graph = store.resolve_graph_locator(&req.graph)?;
    let entry = store.add_graph_note(&actor, &graph, &req.topic, &req.data)?;
    state.ready.notify_waiters();
    Ok(Json(entry).into_response())
}

async fn node_add(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> ApiResult {
    let actor = actor(&headers)?;
    let req: NodeAdd = parse(&body)?;
    let mut store = lock(&state);
    let graph = store.resolve_graph_locator(&req.graph)?;
    let node = store.add_node(&actor, &graph, &req.name, &req.content)?;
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
    let graph = lock(&state).resolve_graph_locator(&req.graph)?;
    let claimed = lock(&state).claim_next(&actor, &graph)?;
    if let Some(node) = claimed {
        state.ready.notify_waiters();
        return claim_next_response(&state, node, q.with_inputs);
    }

    // Without a positive `wait` the endpoint keeps its non-blocking contract.
    let wait = q.wait.unwrap_or(0.0);
    if wait.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) {
        return Ok(StatusCode::NO_CONTENT.into_response());
    }

    // Long-poll: retry until a node is ready or the (capped) deadline passes.
    let wait = wait.min(CLAIM_WAIT_CAP_SECS);
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs_f64(wait);
    loop {
        // Subscribe before the claim attempt so a mutation between attempt and
        // await is not lost; the 250ms backstop covers the registration gap.
        let notified = state.ready.notified();
        let claimed = lock(&state).claim_next(&actor, &graph)?;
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
    let nodes: Vec<(String, Value)> = req.nodes.into_iter().map(|n| (n.name, n.content)).collect();
    let edges: Vec<(String, String)> = req.edges.into_iter().map(|e| (e.from, e.to)).collect();
    let (graph, ids) = lock(&state).import_graph_with_topics(
        &actor,
        &req.name,
        &req.description,
        req.omega_content.as_ref(),
        &nodes,
        &edges,
        &req.topics,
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

async fn node_add_note(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult {
    let actor = actor(&headers)?;
    let req: NodeAddNote = parse(&body)?;
    let entry = lock(&state).add_note(&actor, &req.node, &req.topic, &req.data)?;
    state.ready.notify_waiters();
    Ok(Json(entry).into_response())
}

async fn edge_add(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> ApiResult {
    let actor = actor(&headers)?;
    let req: EdgeRef = parse(&body)?;
    let mut store = lock(&state);
    let graph = store.resolve_graph_locator(&req.graph)?;
    store.add_edge(&actor, &graph, &req.from, &req.to)?;
    Ok(ok_notify(&state))
}

async fn edge_remove(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> ApiResult {
    let actor = actor(&headers)?;
    let req: EdgeRef = parse(&body)?;
    let mut store = lock(&state);
    let graph = store.resolve_graph_locator(&req.graph)?;
    store.tombstone_edge(&actor, &graph, &req.from, &req.to)?;
    Ok(ok_notify(&state))
}

async fn address_register(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult {
    let actor = actor(&headers)?;
    let b: AddressRegister = parse(&body)?;
    let address = lock(&state).register_address(&actor, &b.name, b.provider, &b.session, &b.cwd)?;
    state.mail_ready.notify_waiters();
    state.ready.notify_waiters();
    Ok(Json(address).into_response())
}

async fn address_retire(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult {
    let actor = actor(&headers)?;
    let b: AddressRetire = parse(&body)?;
    lock(&state).retire_address(&actor, &b.id, &b.reason)?;
    state.mail_ready.notify_waiters();
    state.ready.notify_waiters();
    Ok(ok())
}

async fn address_retry_delivery(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult {
    let actor = actor(&headers)?;
    let b: AddressRef = parse(&body)?;
    lock(&state).retry_delivery(&actor, &b.id)?;
    state.mail_ready.notify_waiters();
    state.ready.notify_waiters();
    Ok(ok())
}

async fn address_skip_delivery(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult {
    let actor = actor(&headers)?;
    let b: AddressSkip = parse(&body)?;
    lock(&state).skip_delivery(&actor, &b.id, b.event_id)?;
    state.mail_ready.notify_waiters();
    state.ready.notify_waiters();
    Ok(ok())
}

async fn mail_create(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> ApiResult {
    let actor = actor(&headers)?;
    let b: MailCreate = parse(&body)?;
    let mut store = lock(&state);
    let references = resolve_reference_locators(&store, &b.references)?;
    let mail = store.create_mail_with_topics(
        &actor,
        &b.name,
        &b.from,
        &b.to,
        &b.content,
        &references,
        &b.topics,
    )?;
    drop(store);
    state.mail_ready.notify_waiters();
    state.ready.notify_waiters();
    Ok(Json(mail).into_response())
}

async fn mail_add_entry(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult {
    let actor = actor(&headers)?;
    let b: MailAddEntry = parse(&body)?;
    let mut store = lock(&state);
    let mail = store.resolve_mail_locator(&b.mail)?;
    let references = resolve_reference_locators(&store, &b.references)?;
    let entry = store.add_mail_entry(&actor, &mail, &b.from, &b.content, &references)?;
    drop(store);
    state.mail_ready.notify_waiters();
    state.ready.notify_waiters();
    Ok(Json(entry).into_response())
}

async fn topic_bind(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> ApiResult {
    let actor = actor(&headers)?;
    let b: TopicBind = parse(&body)?;
    let mut store = lock(&state);
    let object = resolve_target_locator(&store, b.kind, &b.object)?;
    let binding = store.bind_topic(&actor, &b.address, b.kind, &object)?;
    state.ready.notify_waiters();
    Ok(Json(binding).into_response())
}

async fn topic_remove(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> ApiResult {
    let actor = actor(&headers)?;
    let b: TopicRemove = parse(&body)?;
    let binding = lock(&state).remove_topic(&actor, &b.address)?;
    state.ready.notify_waiters();
    Ok(Json(binding).into_response())
}

async fn chat_create(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> ApiResult {
    let actor = actor(&headers)?;
    let b: ChatCreate = parse(&body)?;
    let chat = lock(&state).create_chat(&actor, &b.name, &b.from, &b.addresses)?;
    state.mail_ready.notify_waiters();
    state.ready.notify_waiters();
    Ok(Json(chat).into_response())
}

async fn chat_join(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> ApiResult {
    let actor = actor(&headers)?;
    let b: ChatMembershipMutation = parse(&body)?;
    let mut store = lock(&state);
    let chat = store.resolve_chat_locator(&b.chat)?;
    let membership = store.join_chat(&actor, &chat, &b.address)?;
    drop(store);
    state.mail_ready.notify_waiters();
    state.ready.notify_waiters();
    Ok(Json(membership).into_response())
}

async fn chat_leave(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> ApiResult {
    let actor = actor(&headers)?;
    let b: ChatMembershipMutation = parse(&body)?;
    let mut store = lock(&state);
    let chat = store.resolve_chat_locator(&b.chat)?;
    let membership = store.leave_chat(&actor, &chat, &b.address)?;
    drop(store);
    state.mail_ready.notify_waiters();
    state.ready.notify_waiters();
    Ok(Json(membership).into_response())
}

async fn chat_send(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> ApiResult {
    let actor = actor(&headers)?;
    let b: ChatSend = parse(&body)?;
    let mut store = lock(&state);
    let chat = store.resolve_chat_locator(&b.chat)?;
    let references = resolve_reference_locators(&store, &b.references)?;
    let entry = store.send_chat(&actor, &chat, &b.from, &b.content, &references)?;
    drop(store);
    state.mail_ready.notify_waiters();
    state.ready.notify_waiters();
    Ok(Json(entry).into_response())
}

async fn node_heartbeat(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult {
    let actor = actor(&headers)?;
    let req: NodeRef = parse(&body)?;
    lock(&state).heartbeat(&actor, &req.node)?;
    Ok(ok_notify(&state))
}

async fn graph_reclaim_stale(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult {
    let actor = actor(&headers)?;
    let req: GraphRefBody = parse(&body)?;
    // A reclaim flips expired claims back to open, so it can grow the ready set.
    let mut store = lock(&state);
    let graph = store.resolve_graph_locator(&req.graph)?;
    let reclaimed = store.reclaim_expired(&actor, &graph)?;
    state.ready.notify_waiters();
    Ok(Json(json!({"reclaimed": reclaimed})).into_response())
}

/// Checkpoint the WAL on demand. An admin op, not a graph mutation, so it needs
/// no `X-Cog-Actor`.
async fn admin_checkpoint(State(state): State<AppState>) -> ApiResult {
    lock(&state).checkpoint()?;
    Ok(ok())
}

async fn addresses(State(state): State<AppState>) -> ApiResult {
    Ok(Json(lock(&state).list_addresses()?).into_response())
}

async fn address_get(State(state): State<AppState>, Path(id): Path<String>) -> ApiResult {
    let id = HashId::from_stored(id);
    let address = lock(&state)
        .get_address(&id)?
        .ok_or(Error::NotFound("agent address"))?;
    Ok(Json(address).into_response())
}

async fn address_delivery_status(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult {
    let status = lock(&state).address_delivery_status(&HashId::from_stored(id))?;
    Ok(Json(status).into_response())
}

async fn mails(State(state): State<AppState>) -> ApiResult {
    Ok(Json(lock(&state).list_mails()?).into_response())
}

async fn mail_get(State(state): State<AppState>, Path(id): Path<String>) -> ApiResult {
    let store = lock(&state);
    let id = store.resolve_mail_locator(&id)?;
    let mail = store.get_mail(&id)?.ok_or(Error::NotFound("mail"))?;
    Ok(Json(mail).into_response())
}

async fn topic_resolve(
    State(state): State<AppState>,
    Query(q): Query<TopicResolveQuery>,
) -> ApiResult {
    Ok(Json(lock(&state).resolve_topic(&q.address)?).into_response())
}

async fn topics(State(state): State<AppState>, Query(q): Query<TopicsQuery>) -> ApiResult {
    let bindings =
        lock(&state).list_topic_bindings(q.prefix.as_ref(), q.kind, q.after.as_ref(), q.limit)?;
    Ok(Json(bindings).into_response())
}

async fn chat_get(State(state): State<AppState>, Path(locator): Path<String>) -> ApiResult {
    let store = lock(&state);
    let id = store.resolve_chat_locator(&locator)?;
    let chat = store.get_chat(&id)?.ok_or(Error::NotFound("Chat"))?;
    Ok(Json(chat).into_response())
}

async fn chat_members(State(state): State<AppState>, Path(locator): Path<String>) -> ApiResult {
    let store = lock(&state);
    let id = store.resolve_chat_locator(&locator)?;
    Ok(Json(store.chat_members(&id)?).into_response())
}

async fn chat_history(
    State(state): State<AppState>,
    Path(locator): Path<String>,
    Query(q): Query<MailFeedQuery>,
) -> ApiResult {
    let store = lock(&state);
    let id = store.resolve_chat_locator(&locator)?;
    Ok(Json(store.chat_entries(&id, q.since, q.limit)?).into_response())
}

async fn mail_inbox(
    State(state): State<AppState>,
    Path(address): Path<String>,
    Query(q): Query<MailFeedQuery>,
) -> ApiResult {
    let feed = lock(&state).mail_inbox(&HashId::from_stored(address), q.since, q.limit)?;
    Ok(Json(feed).into_response())
}

async fn mail_bulletins(
    State(state): State<AppState>,
    Query(q): Query<MailFeedQuery>,
) -> ApiResult {
    Ok(Json(lock(&state).mail_bulletins(q.since, q.limit)?).into_response())
}

async fn object_get(
    State(state): State<AppState>,
    Path((kind, id)): Path<(String, String)>,
) -> ApiResult {
    let store = lock(&state);
    let reference = ObjectReference {
        kind,
        id: HashId::from_stored(id),
    };
    let reference = resolve_reference_locators(&store, std::slice::from_ref(&reference))?
        .into_iter()
        .next()
        .expect("one reference");
    let object = store.resolve_object(&reference)?;
    Ok(Json(object).into_response())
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
    let store = lock(&state);
    let id = store.resolve_graph_locator(&id)?;
    let graph = store.get_graph(&id)?.ok_or(Error::NotFound("graph"))?;
    Ok(Json(graph).into_response())
}

async fn graph_status(State(state): State<AppState>, Path(id): Path<String>) -> ApiResult {
    let store = lock(&state);
    let id = store.resolve_graph_locator(&id)?;
    let state_ = store.graph_state(&id)?.ok_or(Error::NotFound("graph"))?;
    Ok(Json(state_).into_response())
}

async fn graph_ready(State(state): State<AppState>, Path(id): Path<String>) -> ApiResult {
    let store = lock(&state);
    let id = store.resolve_graph_locator(&id)?;
    let ready = store.ready_set(&id)?;
    Ok(Json(ready).into_response())
}

async fn graph_islands(State(state): State<AppState>, Path(id): Path<String>) -> ApiResult {
    let store = lock(&state);
    let id = store.resolve_graph_locator(&id)?;
    let islands = store.islands(&id)?;
    Ok(Json(islands).into_response())
}

async fn graph_nodes(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<NodesQuery>,
) -> ApiResult {
    let store = lock(&state);
    let id = store.resolve_graph_locator(&id)?;
    let nodes = store.list_nodes(&id, q.include_tombstoned)?;
    Ok(Json(nodes).into_response())
}

async fn graph_edges(State(state): State<AppState>, Path(id): Path<String>) -> ApiResult {
    let store = lock(&state);
    let id = store.resolve_graph_locator(&id)?;
    let edges = store.list_edges(&id)?;
    Ok(Json(edges).into_response())
}

/// A graph's log, or the spec-ops event feed over it. `?since=&limit=&kind=`
/// (repeatable) filter; `?follow=true` upgrades to an SSE stream that replays the
/// filtered backlog then tails new entries. See [`log_response`].
async fn graph_log(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Query(pairs): Query<Vec<(String, String)>>,
) -> ApiResult {
    let (filter, follow) = parse_log_query(pairs, &headers)?;
    let id = lock(&state).resolve_graph_locator(&id)?;
    Ok(log_response(state, LogOwner::Graph(id), filter, follow))
}

/// Notes owned directly by a graph (spec-notes). Optional `?topic=<t>` filter;
/// an absent or empty topic means no filter. A read, so no actor.
async fn graph_notes(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<NotesQuery>,
) -> ApiResult {
    let topic = q.topic.as_deref().filter(|t| !t.is_empty());
    let store = lock(&state);
    let id = store.resolve_graph_locator(&id)?;
    let notes = store.graph_notes(&id, topic)?;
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
    let store = lock(&state);
    let id = store.resolve_graph_locator(&id)?;
    let groups = store.graph_node_notes(&id, topic)?;
    Ok(Json(groups).into_response())
}

async fn graph_render(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<RenderQuery>,
) -> ApiResult {
    let mode_str = q.mode.as_deref().unwrap_or("ascii").to_string();
    let mode = cog_core::render::Mode::parse(&mode_str)
        .ok_or_else(|| ApiError::BadRequest("unknown render mode".to_string()))?;
    let text = {
        let store = lock(&state);
        let id = store.resolve_graph_locator(&id)?;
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

/// A node's log, or the spec-ops event feed over it. Same params as [`graph_log`].
async fn node_log(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Query(pairs): Query<Vec<(String, String)>>,
) -> ApiResult {
    let (filter, follow) = parse_log_query(pairs, &headers)?;
    Ok(log_response(
        state,
        LogOwner::Node(HashId::from_stored(id)),
        filter,
        follow,
    ))
}

/// Which log an event-feed read targets. Dispatches to the matching store read.
enum LogOwner {
    Graph(HashId),
    Node(HashId),
}

impl LogOwner {
    /// Read the filtered log, locking the store and dropping the guard before
    /// returning — the caller never holds it across an `.await`.
    fn read(&self, state: &AppState, filter: &LogFilter) -> Result<Vec<LogEntry>, Error> {
        let store = lock(state);
        match self {
            LogOwner::Graph(id) => store.graph_log_filtered(id, filter),
            LogOwner::Node(id) => store.node_log_filtered(id, filter),
        }
    }
}

/// Parse the event-feed query params. `kind` is repeatable (OR); an empty `kind`
/// value is ignored. `follow` is truthy for `true`, `1`, or a bare `?follow`. A
/// `Last-Event-ID` header seeds `since` when no `since` param is given (spec-ops).
fn parse_log_query(
    pairs: Vec<(String, String)>,
    headers: &HeaderMap,
) -> Result<(LogFilter, bool), ApiError> {
    let mut filter = LogFilter::default();
    let mut follow = false;
    for (k, v) in pairs {
        match k.as_str() {
            "since" => {
                filter.since = Some(
                    v.parse::<i64>()
                        .map_err(|_| ApiError::BadRequest("since must be an integer".into()))?,
                )
            }
            "limit" => {
                filter.limit = Some(
                    v.parse::<i64>()
                        .map_err(|_| ApiError::BadRequest("limit must be an integer".into()))?,
                )
            }
            "kind" => {
                if !v.is_empty() {
                    filter.kinds.push(v);
                }
            }
            "follow" => follow = v.is_empty() || v == "true" || v == "1",
            _ => {}
        }
    }
    if filter.since.is_none()
        && let Some(seq) = headers
            .get("last-event-id")
            .and_then(|h| h.to_str().ok())
            .and_then(|s| s.parse::<i64>().ok())
    {
        filter.since = Some(seq);
    }
    Ok((filter, follow))
}

/// One SSE event for a log entry: `id:` is the entry `seq` (so a reconnecting
/// client can resume via `Last-Event-ID`), the JSON data is the entry itself.
fn log_event(entry: &LogEntry) -> Event {
    Event::default()
        .id(entry.seq.to_string())
        .json_data(entry)
        .expect("log entry serializes")
}

/// Serve a filtered log read (`follow=false`) as a JSON array, or (`follow=true`)
/// as an SSE stream that first replays the filtered backlog — each event tagged
/// with its `seq` — then, on every mutation, emits entries appended after the
/// last one sent. `limit` bounds only the initial backlog, never the live tail.
/// A missing owner streams an empty backlog rather than erroring, matching watch.
fn log_response(state: AppState, owner: LogOwner, filter: LogFilter, follow: bool) -> Response {
    if !follow {
        return match owner.read(&state, &filter) {
            Ok(log) => Json(log).into_response(),
            Err(e) => ApiError::from(e).into_response(),
        };
    }
    let kinds = filter.kinds.clone();
    let stream = async_stream::stream! {
        // Initial backlog: honor since/limit/kind. Then tail with no limit,
        // advancing `since` past the last-sent seq so nothing repeats or is lost.
        let mut last = filter.since;
        if let Ok(entries) = owner.read(&state, &filter) {
            for e in entries {
                last = Some(e.seq);
                yield Ok::<Event, std::convert::Infallible>(log_event(&e));
            }
        }
        loop {
            state.ready.notified().await;
            let tail = LogFilter { since: last, limit: None, kinds: kinds.clone() };
            if let Ok(entries) = owner.read(&state, &tail) {
                for e in entries {
                    last = Some(e.seq);
                    yield Ok(log_event(&e));
                }
            }
        }
    };
    Sse::new(stream)
        .keep_alive(KeepAlive::default())
        .into_response()
}

/// The installation-wide durable mutation journal. A plain read returns a
/// page with its high-water cursor; `follow=true` replays then tails as SSE.
async fn installation_events(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(pairs): Query<Vec<(String, String)>>,
) -> ApiResult {
    let (filter, follow) = parse_installation_event_query(pairs, &headers)?;
    if !follow {
        return Ok(Json(lock(&state).installation_events(&filter)?).into_response());
    }
    Ok(installation_event_response(state, filter))
}

fn parse_installation_event_query(
    pairs: Vec<(String, String)>,
    headers: &HeaderMap,
) -> Result<(InstallationEventFilter, bool), ApiError> {
    let mut filter = InstallationEventFilter::default();
    let mut follow = false;
    for (key, value) in pairs {
        match key.as_str() {
            "since" => {
                filter.since = Some(
                    value
                        .parse()
                        .map_err(|_| ApiError::BadRequest("since must be an integer".to_owned()))?,
                )
            }
            "limit" => {
                filter.limit = Some(
                    value
                        .parse()
                        .map_err(|_| ApiError::BadRequest("limit must be an integer".to_owned()))?,
                )
            }
            "kind" if !value.is_empty() => filter.kinds.push(value),
            "entity_kind" if !value.is_empty() => filter.entity_kinds.push(value),
            "topic" => {
                let value = value.strip_prefix('%').unwrap_or(&value);
                filter.topic = Some(if value.contains("::") {
                    value
                        .parse::<TopicAddress>()
                        .map_err(|error| ApiError::BadRequest(error.to_string()))?
                        .as_str()
                        .to_owned()
                } else {
                    value
                        .parse::<TopicPath>()
                        .map_err(|error| ApiError::BadRequest(error.to_string()))?
                        .as_str()
                        .to_owned()
                });
            }
            "address" if !value.is_empty() => {
                filter.address = Some(HashId::from_stored(value));
            }
            "follow" => follow = value.is_empty() || value == "true" || value == "1",
            _ => {}
        }
    }
    if filter.since.is_none()
        && let Some(event_id) = headers
            .get("last-event-id")
            .and_then(|header| header.to_str().ok())
            .and_then(|value| value.parse::<i64>().ok())
    {
        filter.since = Some(event_id);
    }
    Ok((filter, follow))
}

fn installation_event(event: &InstallationEvent) -> Event {
    Event::default()
        .event("mutation")
        .id(event.event_id.to_string())
        .json_data(event)
        .expect("installation event serializes")
}

fn read_installation_events(
    state: &AppState,
    filter: &InstallationEventFilter,
) -> Result<cog_core::InstallationEventPage, Error> {
    let store = lock(state);
    store.installation_events(filter)
}

fn installation_event_response(state: AppState, filter: InstallationEventFilter) -> Response {
    let stream = async_stream::stream! {
        let mut cursor = filter.since.unwrap_or(0);
        let mut initial = filter.clone();
        if let Ok(page) = read_installation_events(&state, &initial) {
            if page.events.is_empty() {
                cursor = page.cursor;
            }
            for event in page.events {
                cursor = event.event_id;
                yield Ok::<Event, std::convert::Infallible>(installation_event(&event));
            }
        }
        // Register the wake before each read to close the query/await race. The
        // periodic backstop also observes broker-owned mutations that bypass an
        // HTTP handler and therefore have no direct wake signal.
        loop {
            let notified = state.ready.notified();
            initial.since = Some(cursor);
            initial.limit = Some(1_000);
            let page = read_installation_events(&state, &initial);
            let mut emitted = false;
            if let Ok(page) = page {
                if page.events.is_empty() {
                    cursor = page.cursor;
                }
                for event in page.events {
                    emitted = true;
                    cursor = event.event_id;
                    yield Ok(installation_event(&event));
                }
            }
            if emitted {
                continue;
            }
            tokio::select! {
                _ = notified => {}
                _ = tokio::time::sleep(std::time::Duration::from_millis(250)) => {}
            }
        }
    };
    Sse::new(stream)
        .keep_alive(KeepAlive::default())
        .into_response()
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
async fn graph_events(State(state): State<AppState>, Path(id): Path<String>) -> ApiResult {
    let id = if id.contains("::") {
        lock(&state).resolve_graph_locator(&id)?
    } else {
        HashId::from_stored(id)
    };
    let stream = async_stream::stream! {
        // The store guard is taken only inside `snapshot` and dropped before the
        // yield, so it never spans the `.await` on the next notification.
        yield Ok::<Event, std::convert::Infallible>(snapshot(&state, &id));
        loop {
            state.ready.notified().await;
            yield Ok(snapshot(&state, &id));
        }
    };
    Ok(Sse::new(stream)
        .keep_alive(KeepAlive::default())
        .into_response())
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
    Event::default()
        .json_data(data)
        .expect("snapshot serializes")
}

async fn health() -> Json<Value> {
    Json(json!({"status": "ok", "version": env!("CARGO_PKG_VERSION")}))
}

/// The note-topic policy loaded by the running server. This intentionally reads
/// the store's startup state instead of re-reading `.cog.config`.
async fn config_valid_topics(State(state): State<AppState>) -> Json<Value> {
    let valid_topics = lock(&state).valid_note_topics();
    Json(json!({
        "restricted": valid_topics.is_some(),
        "valid_topics": valid_topics.unwrap_or_default(),
    }))
}
