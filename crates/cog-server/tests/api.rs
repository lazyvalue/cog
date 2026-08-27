//! Integration tests: drive the router over real HTTP against an in-memory store.
//!
//! Each test spawns a fresh server on an ephemeral port in a background thread
//! (its own tokio runtime) and hits it with a blocking reqwest client.

use std::collections::BTreeSet;
use std::io::BufRead;
use std::sync::{Arc, Mutex};

use cog_core::{Provider, plan_delivery};
use cog_store::Store;
use reqwest::StatusCode;
use reqwest::blocking::Client;
use serde_json::{Value, json};

/// Start a server over a fresh in-memory store; return its base URL.
fn spawn_server() -> String {
    spawn_server_with_store(Store::open_in_memory().unwrap())
}

/// Start a server with a caller-configured store.
fn spawn_server_with_store(store: Store) -> String {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async move {
            let state = Arc::new(Mutex::new(store));
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            tx.send(listener.local_addr().unwrap()).unwrap();
            cog_server::serve(listener, state).await.unwrap();
        });
    });
    format!("http://{}", rx.recv().unwrap())
}

#[test]
fn configured_note_topics_are_enforced_over_http() {
    let valid_topics = BTreeSet::from(["decision".to_owned()]);
    let store = Store::open_in_memory_with_valid_note_topics(Some(valid_topics)).unwrap();
    let base = spawn_server_with_store(store);
    let client = Client::new();
    let graph: Value = post(
        &client,
        &base,
        "/v1/graph/create",
        "tester",
        json!({"name": "g", "description": ""}),
    )
    .json()
    .unwrap();

    let allowed = post(
        &client,
        &base,
        "/v1/graph/add-note",
        "tester",
        json!({"graph": graph["id"], "topic": "decision", "data": {}}),
    );
    assert_eq!(allowed.status(), StatusCode::OK);

    let rejected = post(
        &client,
        &base,
        "/v1/graph/add-note",
        "tester",
        json!({"graph": graph["id"], "topic": "progress", "data": {}}),
    );
    assert_error(rejected, StatusCode::BAD_REQUEST, "invalid_topic");
}

/// POST a mutation with the given actor header and JSON body.
fn post(
    client: &Client,
    base: &str,
    path: &str,
    actor: &str,
    body: Value,
) -> reqwest::blocking::Response {
    client
        .post(format!("{base}{path}"))
        .header("X-Cog-Actor", actor)
        .json(&body)
        .send()
        .unwrap()
}

/// Assert an error response has the given status and `error.code`.
fn assert_error(resp: reqwest::blocking::Response, status: StatusCode, code: &str) {
    assert_eq!(resp.status(), status, "unexpected status");
    let body: Value = resp.json().unwrap();
    assert_eq!(body["error"]["code"], code, "unexpected error code");
}

#[test]
fn health_reports_ok() {
    let base = spawn_server();
    let resp = Client::new()
        .get(format!("{base}/v1/health"))
        .send()
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = resp.json().unwrap();
    assert_eq!(body["status"], "ok");
    assert!(body["version"].is_string());
}

#[test]
fn delivery_status_exposes_coalescing_window_and_active_attempt() {
    let mut store = Store::open_in_memory().unwrap();
    let sender = store
        .register_address("operator", "sender", Provider::Codex, "sender", "/repo")
        .unwrap();
    let recipient = store
        .register_address(
            "operator",
            "recipient",
            Provider::Claude,
            "recipient",
            "/repo",
        )
        .unwrap();
    store
        .create_mail(
            "operator",
            "wake",
            &sender.id,
            std::slice::from_ref(&recipient.id),
            &json!({"body":"work"}),
            &[],
        )
        .unwrap();
    let pending = store.pending_delivery(&recipient.id, None).unwrap();
    let plan = plan_delivery(&pending, usize::MAX).unwrap();
    store
        .observe_delivery_window(
            "broker",
            &recipient.id,
            plan.batch.highest_event_id,
            100,
            30,
            60,
        )
        .unwrap();
    let attempt = store
        .begin_delivery_attempt("broker", &recipient.id, &plan)
        .unwrap();
    let base = spawn_server_with_store(store);

    let status: Value = Client::new()
        .get(format!(
            "{base}/v1/address/{}/delivery-status",
            recipient.id
        ))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(status["state"], "in_flight");
    assert_eq!(status["window"]["pending_since"], 100);
    assert_eq!(status["window"]["deliver_after"], 130);
    assert_eq!(status["attempt"]["id"], attempt.id);
    assert_eq!(status["attempt"]["entry_count"], 1);
    assert_eq!(status["offline_since"], Value::Null);
}

#[test]
fn valid_topics_reports_configured_and_unrestricted_policy() {
    let unrestricted: Value = Client::new()
        .get(format!("{}/v1/config/valid-topics", spawn_server()))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(
        unrestricted,
        json!({"restricted": false, "valid_topics": []})
    );

    let valid_topics = BTreeSet::from(["verification".to_owned(), "decision".to_owned()]);
    let configured = spawn_server_with_store(
        Store::open_in_memory_with_valid_note_topics(Some(valid_topics)).unwrap(),
    );
    let configured: Value = Client::new()
        .get(format!("{configured}/v1/config/valid-topics"))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(
        configured,
        json!({
            "restricted": true,
            "valid_topics": ["decision", "verification"]
        })
    );
}

#[test]
fn installation_events_recall_filters_and_resume() {
    let base = spawn_server();
    let client = Client::new();
    let address: Value = post(
        &client,
        &base,
        "/v1/address/register",
        "operator",
        json!({"name":"agent","provider":"codex","session":"events","cwd":"/repo"}),
    )
    .json()
    .unwrap();
    post(
        &client,
        &base,
        "/v1/graph/create",
        "operator",
        json!({"name":"plan","description":"","topics":["project23/migrations::plan"]}),
    );

    let topic_page: Value = client
        .get(format!("{base}/v1/events"))
        .query(&[
            ("since", "0"),
            ("kind", "topic_bound"),
            ("topic", "%project23"),
        ])
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert!(topic_page["cursor"].as_i64().unwrap() > 0);
    assert_eq!(topic_page["events"].as_array().unwrap().len(), 1);
    assert_eq!(topic_page["events"][0]["entity_kind"], "topic_binding");
    assert_eq!(
        topic_page["events"][0]["topic_addresses"],
        json!(["project23/migrations::plan"])
    );

    let address_page: Value = client
        .get(format!("{base}/v1/events"))
        .query(&[("address", address["id"].as_str().unwrap())])
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(address_page["events"][0]["kind"], "address_registered");

    let cursor = topic_page["cursor"].as_i64().unwrap().to_string();
    let resumed: Value = client
        .get(format!("{base}/v1/events"))
        .header("Last-Event-ID", cursor)
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert!(resumed["events"].as_array().unwrap().is_empty());
}

#[test]
fn installation_events_follow_uses_resumable_sse_frames() {
    let base = spawn_server();
    let client = Client::new();
    post(
        &client,
        &base,
        "/v1/graph/create",
        "operator",
        json!({"name":"plan","description":"","topics":["project23::plan"]}),
    );
    let response = client
        .get(format!(
            "{base}/v1/events?since=0&kind=topic_bound&follow=true"
        ))
        .send()
        .unwrap();
    assert_eq!(
        response.headers()["content-type"].to_str().unwrap(),
        "text/event-stream"
    );
    let mut reader = std::io::BufReader::new(response);
    let mut id = None;
    let mut event = None;
    let mut data = None;
    for _ in 0..10 {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let line = line.trim_end();
        if let Some(value) = line.strip_prefix("id: ") {
            id = Some(value.parse::<i64>().unwrap());
        } else if let Some(value) = line.strip_prefix("event: ") {
            event = Some(value.to_owned());
        } else if let Some(value) = line.strip_prefix("data: ") {
            data = Some(serde_json::from_str::<Value>(value).unwrap());
            break;
        }
    }
    let data = data.expect("SSE data frame");
    assert_eq!(event.as_deref(), Some("mutation"));
    assert_eq!(id, data["event_id"].as_i64());
    assert_eq!(data["entity_kind"], "topic_binding");
}

#[test]
fn hierarchical_topics_and_chats_round_trip_over_http() {
    let base = spawn_server();
    let client = Client::new();
    let creator: Value = post(
        &client,
        &base,
        "/v1/address/register",
        "operator",
        json!({"name":"creator","provider":"codex","session":"s1","cwd":"/repo"}),
    )
    .json()
    .unwrap();
    let member: Value = post(
        &client,
        &base,
        "/v1/address/register",
        "operator",
        json!({"name":"member","provider":"claude","session":"s2","cwd":"/repo"}),
    )
    .json()
    .unwrap();

    let graph: Value = post(
        &client,
        &base,
        "/v1/graph/create",
        "creator",
        json!({
            "name":"migration-plan",
            "description":"",
            "topics":["project23/migrations::plan","all-migrations::plan"]
        }),
    )
    .json()
    .unwrap();
    let bindings: Value = client
        .get(format!("{base}/v1/topics"))
        .query(&[("prefix", "project23")])
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(bindings.as_array().unwrap().len(), 1);
    assert_eq!(bindings[0]["object"], graph["id"]);

    let resolved: Value = client
        .get(format!("{base}/v1/topic/resolve"))
        .query(&[("address", "project23/migrations::plan")])
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(resolved["state"], "live");
    assert_eq!(resolved["binding"]["object"], graph["id"]);

    let graph_by_topic: Value = client
        .get(format!("{base}/v1/graph/project23%2Fmigrations%3A%3Aplan"))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(graph_by_topic["id"], graph["id"]);

    let graph_by_marked_topic: Value = client
        .get(format!(
            "{base}/v1/graph/%25project23%2Fmigrations%3A%3Aplan"
        ))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(graph_by_marked_topic["id"], graph["id"]);

    let chat: Value = post(
        &client,
        &base,
        "/v1/chat/create",
        "creator",
        json!({
            "name":"migration-team",
            "from":creator["id"],
            "addresses":["project23::chat"]
        }),
    )
    .json()
    .unwrap();
    let joined = post(
        &client,
        &base,
        "/v1/chat/join",
        "member",
        json!({"chat":"project23::chat","address":member["id"]}),
    );
    assert_eq!(joined.status(), StatusCode::OK);

    let entry: Value = post(
        &client,
        &base,
        "/v1/chat/send",
        "creator",
        json!({
            "chat":"project23::chat",
            "from":creator["id"],
            "content":{"body":"ready"},
            "references":[{"kind":"graph","id":"project23/migrations::plan"}]
        }),
    )
    .json()
    .unwrap();
    assert_eq!(entry["chat"], chat["id"]);
    assert_eq!(entry["references"][0]["id"], graph["id"]);

    let archive: Value = client
        .get(format!("{base}/v1/chat/project23%3A%3Achat/history"))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(archive.as_array().unwrap().len(), 1);
    assert_eq!(archive[0]["content"]["body"], "ready");
}

#[test]
fn empty_or_omitted_topic_prefix_lists_all_while_paths_stay_scoped() {
    let base = spawn_server();
    let client = Client::new();
    post(
        &client,
        &base,
        "/v1/graph/create",
        "creator",
        json!({
            "name":"plan",
            "description":"",
            "topics":["project23/migrations::plan","project24::overview"]
        }),
    );
    post(
        &client,
        &base,
        "/v1/graph/create",
        "creator",
        json!({"name":"design","description":"","topics":["project23::design"]}),
    );

    let all = client
        .get(format!("{base}/v1/topics?prefix="))
        .send()
        .unwrap();
    assert_eq!(all.status(), StatusCode::OK);
    let all: Value = all.json().unwrap();
    assert_eq!(all.as_array().unwrap().len(), 3);

    let omitted: Value = client
        .get(format!("{base}/v1/topics"))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(omitted, all);

    let scoped: Value = client
        .get(format!("{base}/v1/topics"))
        .query(&[("prefix", "project23")])
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(scoped.as_array().unwrap().len(), 2);

    let malformed = client
        .get(format!("{base}/v1/topics"))
        .query(&[("prefix", "Bad::path")])
        .send()
        .unwrap();
    assert_eq!(malformed.status(), StatusCode::BAD_REQUEST);
}

#[test]
fn graph_create_returns_graph_with_id() {
    let base = spawn_server();
    let client = Client::new();
    let resp = post(
        &client,
        &base,
        "/v1/graph/create",
        "tester",
        json!({"name": "g", "description": "d"}),
    );
    assert_eq!(resp.status(), StatusCode::OK);
    let graph: Value = resp.json().unwrap();
    assert!(graph["id"].as_str().is_some_and(|s| !s.is_empty()));
    assert!(graph["omega"].as_str().is_some());
    assert_eq!(graph["sealed"], false);
}

#[test]
fn address_mail_bulletin_and_object_api_round_trip() {
    let base = spawn_server();
    let client = Client::new();
    let alice: Value = post(
        &client,
        &base,
        "/v1/address/register",
        "operator",
        json!({"name":"alice","provider":"codex","session":"thread-a","cwd":"/repo"}),
    )
    .json()
    .unwrap();
    let bob: Value = post(
        &client,
        &base,
        "/v1/address/register",
        "operator",
        json!({"name":"bob","provider":"claude","session":"session-b","cwd":"/repo"}),
    )
    .json()
    .unwrap();
    let graph: Value = post(
        &client,
        &base,
        "/v1/graph/create",
        "operator",
        json!({"name":"work","description":""}),
    )
    .json()
    .unwrap();
    let mail: Value = post(
        &client,
        &base,
        "/v1/mail/create",
        "operator",
        json!({"name":"coordination","from":alice["id"],"to":[bob["id"]],
            "content":{"body":"start"},"references":[{"kind":"graph","id":graph["id"]}]}),
    )
    .json()
    .unwrap();
    assert_eq!(mail["entries"][0]["references"][0]["state"], "live");

    let reply = post(
        &client,
        &base,
        "/v1/mail/add-entry",
        "bob-actor",
        json!({"mail":mail["id"],"from":bob["id"],"content":{"body":"ack"}}),
    );
    assert_eq!(reply.status(), StatusCode::OK);
    let inbox: Vec<Value> = client
        .get(format!(
            "{base}/v1/mail/inbox/{}?since=0&limit=10",
            alice["id"].as_str().unwrap()
        ))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(inbox.len(), 1);
    assert_eq!(inbox[0]["entry"]["content"]["body"], "ack");

    let bulletin = post(
        &client,
        &base,
        "/v1/mail/create",
        "operator",
        json!({"name":"notice","from":alice["id"],"content":{"notice":true}}),
    );
    assert_eq!(bulletin.status(), StatusCode::OK);
    let bulletins: Vec<Value> = client
        .get(format!("{base}/v1/mail/bulletins?since=0&limit=10"))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(bulletins.len(), 1);

    let object: Value = client
        .get(format!(
            "{base}/v1/object/graph/{}",
            graph["id"].as_str().unwrap()
        ))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(object["state"], "live");

    let addresses: Vec<Value> = client
        .get(format!("{base}/v1/addresses"))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(addresses.len(), 2);
}

#[test]
fn mail_api_maps_retired_and_unsupported_reference_errors() {
    let base = spawn_server();
    let client = Client::new();
    let address: Value = post(
        &client,
        &base,
        "/v1/address/register",
        "operator",
        json!({"name":"alice","provider":"codex","session":"thread-a","cwd":"/repo"}),
    )
    .json()
    .unwrap();
    let unsupported = post(
        &client,
        &base,
        "/v1/mail/create",
        "operator",
        json!({"name":"bad","from":address["id"],"content":{},
            "references":[{"kind":"future","id":"x"}]}),
    );
    assert_error(
        unsupported,
        StatusCode::UNPROCESSABLE_ENTITY,
        "unsupported_object_kind",
    );
    assert_eq!(
        post(
            &client,
            &base,
            "/v1/address/retire",
            "operator",
            json!({"id":address["id"],"reason":"done"}),
        )
        .status(),
        StatusCode::OK
    );
    let retired = post(
        &client,
        &base,
        "/v1/mail/create",
        "operator",
        json!({"name":"late","from":address["id"],"content":{}}),
    );
    assert_error(retired, StatusCode::CONFLICT, "retired_address");
}

#[test]
fn mutation_without_actor_is_rejected() {
    let base = spawn_server();
    let resp = Client::new()
        .post(format!("{base}/v1/graph/create"))
        .json(&json!({"name": "g", "description": "d"}))
        .send()
        .unwrap();
    assert_error(resp, StatusCode::BAD_REQUEST, "actor_required");
}

#[test]
fn unknown_graph_is_not_found() {
    let base = spawn_server();
    let resp = Client::new()
        .get(format!("{base}/v1/graph/nope"))
        .send()
        .unwrap();
    assert_error(resp, StatusCode::NOT_FOUND, "not_found");
}

#[test]
fn full_flow_create_add_edge_claim_close() {
    let base = spawn_server();
    let client = Client::new();

    let graph: Value = post(
        &client,
        &base,
        "/v1/graph/create",
        "a",
        json!({"name": "g", "description": "d"}),
    )
    .json()
    .unwrap();
    let gid = graph["id"].as_str().unwrap().to_string();
    let omega = graph["omega"].as_str().unwrap().to_string();

    let node: Value = post(
        &client,
        &base,
        "/v1/node/add",
        "a",
        json!({"graph": gid, "name": "task-1", "content": {"task": 1}}),
    )
    .json()
    .unwrap();
    let nid = node["id"].as_str().unwrap().to_string();
    assert_eq!(node["name"], "task-1");

    // Node depends on omega: it is the ready frontier while open.
    let resp = post(
        &client,
        &base,
        "/v1/edge/add",
        "a",
        json!({"graph": gid, "from": nid, "to": omega}),
    );
    assert_eq!(resp.status(), StatusCode::OK);

    let ready: Vec<String> = client
        .get(format!("{base}/v1/graph/{gid}/ready"))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert!(ready.contains(&nid), "open node should be ready");

    let resp = post(&client, &base, "/v1/node/claim", "a", json!({"node": nid}));
    assert_eq!(resp.status(), StatusCode::OK);

    let resp = post(
        &client,
        &base,
        "/v1/node/close",
        "a",
        json!({"node": nid, "resolution": "done"}),
    );
    assert_eq!(resp.status(), StatusCode::OK);

    // The node is now closed; omega becomes the frontier.
    let node: Value = client
        .get(format!("{base}/v1/node/{nid}"))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(node["status"], "done");

    let ready: Vec<String> = client
        .get(format!("{base}/v1/graph/{gid}/ready"))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert!(
        ready.contains(&omega),
        "omega should be ready once its predecessor closes"
    );

    let state: Value = client
        .get(format!("{base}/v1/graph/{gid}/status"))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert!(state["status"].is_string());
    assert_eq!(state["sealed"], false);
}

#[test]
fn close_with_output_shows_on_node() {
    let base = spawn_server();
    let client = Client::new();

    let graph: Value = post(
        &client,
        &base,
        "/v1/graph/create",
        "a",
        json!({"name": "g", "description": "d"}),
    )
    .json()
    .unwrap();
    let gid = graph["id"].as_str().unwrap().to_string();

    let node: Value = post(
        &client,
        &base,
        "/v1/node/add",
        "a",
        json!({"graph": gid, "name": "n", "content": {}}),
    )
    .json()
    .unwrap();
    let nid = node["id"].as_str().unwrap().to_string();

    // Close with an output; the node then carries it.
    let resp = post(&client, &base, "/v1/node/claim", "a", json!({"node": nid}));
    assert_eq!(resp.status(), StatusCode::OK);
    let resp = post(
        &client,
        &base,
        "/v1/node/close",
        "a",
        json!({"node": nid, "resolution": "done", "output": {"result": 42}}),
    );
    assert_eq!(resp.status(), StatusCode::OK);

    let node: Value = client
        .get(format!("{base}/v1/node/{nid}"))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(node["status"], "done");
    assert_eq!(node["output"], json!({"result": 42}));
}

#[test]
fn node_inputs_returns_predecessor_outputs() {
    let base = spawn_server();
    let client = Client::new();

    // a -> c, b -> c. Close a with an output; b stays open (null output).
    let graph: Value = post(
        &client,
        &base,
        "/v1/graph/create",
        "a",
        json!({"name": "g", "description": "d"}),
    )
    .json()
    .unwrap();
    let gid = graph["id"].as_str().unwrap().to_string();

    let a: Value = post(
        &client,
        &base,
        "/v1/node/add",
        "a",
        json!({"graph": gid, "name": "a", "content": {}}),
    )
    .json()
    .unwrap();
    let b: Value = post(
        &client,
        &base,
        "/v1/node/add",
        "a",
        json!({"graph": gid, "name": "b", "content": {}}),
    )
    .json()
    .unwrap();
    let c: Value = post(
        &client,
        &base,
        "/v1/node/add",
        "a",
        json!({"graph": gid, "name": "c", "content": {}}),
    )
    .json()
    .unwrap();
    let aid = a["id"].as_str().unwrap().to_string();
    let bid = b["id"].as_str().unwrap().to_string();
    let cid = c["id"].as_str().unwrap().to_string();

    post(
        &client,
        &base,
        "/v1/edge/add",
        "a",
        json!({"graph": gid, "from": aid, "to": cid}),
    );
    post(
        &client,
        &base,
        "/v1/edge/add",
        "a",
        json!({"graph": gid, "from": bid, "to": cid}),
    );

    // Close a with an output; leave b open.
    post(&client, &base, "/v1/node/claim", "a", json!({"node": aid}));
    let resp = post(
        &client,
        &base,
        "/v1/node/close",
        "a",
        json!({"node": aid, "resolution": "done", "output": {"from": "a"}}),
    );
    assert_eq!(resp.status(), StatusCode::OK);

    let inputs: Vec<Value> = client
        .get(format!("{base}/v1/node/{cid}/inputs"))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(inputs.len(), 2, "c has two predecessors");
    let a_in = inputs
        .iter()
        .find(|i| i["node"] == aid)
        .expect("a is a predecessor");
    assert_eq!(a_in["name"], "a");
    assert_eq!(a_in["output"], json!({"from": "a"}));
    let b_in = inputs
        .iter()
        .find(|i| i["node"] == bid)
        .expect("b is a predecessor");
    assert_eq!(b_in["name"], "b");
    assert_eq!(b_in["output"], Value::Null);
}

#[test]
fn claim_next_with_inputs_bundles_predecessor_output() {
    let base = spawn_server();
    let client = Client::new();

    // p -> q, p -> omega. Close p with an output; q is then the ready frontier.
    let graph: Value = post(
        &client,
        &base,
        "/v1/graph/create",
        "a",
        json!({"name": "g", "description": "d"}),
    )
    .json()
    .unwrap();
    let gid = graph["id"].as_str().unwrap().to_string();
    let omega = graph["omega"].as_str().unwrap().to_string();

    let p: Value = post(
        &client,
        &base,
        "/v1/node/add",
        "a",
        json!({"graph": gid, "name": "p", "content": {}}),
    )
    .json()
    .unwrap();
    let q: Value = post(
        &client,
        &base,
        "/v1/node/add",
        "a",
        json!({"graph": gid, "name": "q", "content": {}}),
    )
    .json()
    .unwrap();
    let pid = p["id"].as_str().unwrap().to_string();
    let qid = q["id"].as_str().unwrap().to_string();

    post(
        &client,
        &base,
        "/v1/edge/add",
        "a",
        json!({"graph": gid, "from": pid, "to": qid}),
    );
    post(
        &client,
        &base,
        "/v1/edge/add",
        "a",
        json!({"graph": gid, "from": qid, "to": omega}),
    );

    // Claim and close p with an output; q becomes ready.
    post(&client, &base, "/v1/node/claim", "a", json!({"node": pid}));
    let resp = post(
        &client,
        &base,
        "/v1/node/close",
        "a",
        json!({"node": pid, "resolution": "done", "output": {"from": "p"}}),
    );
    assert_eq!(resp.status(), StatusCode::OK);

    // With the flag: 200 with {node, inputs}, carrying p's output.
    let resp = post(
        &client,
        &base,
        "/v1/node/claim-next?with_inputs=true",
        "a",
        json!({"graph": gid}),
    );
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = resp.json().unwrap();
    assert_eq!(body["node"]["id"], qid);
    assert_eq!(body["node"]["status"], "claimed");
    let inputs = body["inputs"].as_array().expect("inputs is an array");
    assert_eq!(inputs.len(), 1);
    assert_eq!(inputs[0]["node"], pid);
    assert_eq!(inputs[0]["output"], json!({"from": "p"}));

    // Release q so it is claimable again for the without-flag check.
    let resp = post(
        &client,
        &base,
        "/v1/node/release",
        "a",
        json!({"node": qid}),
    );
    assert_eq!(resp.status(), StatusCode::OK);

    // Without the flag: the bare node, no top-level "inputs" key.
    let resp = post(
        &client,
        &base,
        "/v1/node/claim-next",
        "a",
        json!({"graph": gid}),
    );
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = resp.json().unwrap();
    assert_eq!(body["id"], qid, "response is the bare node object");
    assert!(body.get("inputs").is_none(), "no bundle without the flag");
    assert!(body.get("node").is_none(), "no wrapper without the flag");
}

#[test]
fn render_returns_named_text_in_all_modes() {
    let base = spawn_server();
    let client = Client::new();

    let graph: Value = post(
        &client,
        &base,
        "/v1/graph/create",
        "a",
        json!({"name": "graph-name", "description": "d"}),
    )
    .json()
    .unwrap();
    let gid = graph["id"].as_str().unwrap().to_string();
    let omega = graph["omega"].as_str().unwrap().to_string();

    let node: Value = post(
        &client,
        &base,
        "/v1/node/add",
        "a",
        json!({"graph": gid, "name": "task-1", "content": {"task": 1}}),
    )
    .json()
    .unwrap();
    let nid = node["id"].as_str().unwrap().to_string();

    let resp = post(
        &client,
        &base,
        "/v1/edge/add",
        "a",
        json!({"graph": gid, "from": nid, "to": omega}),
    );
    assert_eq!(resp.status(), StatusCode::OK);

    // Mermaid mode: a flowchart mentioning the omega node.
    let resp = client
        .get(format!("{base}/v1/graph/{gid}/render?mode=mermaid"))
        .send()
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = resp.json().unwrap();
    assert_eq!(body["mode"], "mermaid");
    let text = body["text"].as_str().unwrap();
    assert!(
        text.contains("graph TD"),
        "mermaid text should contain the flowchart header"
    );
    assert!(text.contains("subgraph cog_graph[\"graph-name\"]"));
    assert!(
        text.contains(&omega),
        "mermaid text should mention the omega id"
    );

    // Default mode is ascii.
    let resp = client
        .get(format!("{base}/v1/graph/{gid}/render"))
        .send()
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = resp.json().unwrap();
    assert_eq!(body["mode"], "ascii");
    assert!(
        body["text"]
            .as_str()
            .is_some_and(|s| s.starts_with("graph graph-name (dependency tree)\n"))
    );

    // Frontiers mode carries the same graph identity.
    let resp = client
        .get(format!("{base}/v1/graph/{gid}/render?mode=frontiers"))
        .send()
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = resp.json().unwrap();
    assert_eq!(body["mode"], "frontiers");
    assert!(
        body["text"]
            .as_str()
            .is_some_and(|s| s.starts_with("graph graph-name (frontiers)\n"))
    );

    // An unrecognized mode is rejected.
    let resp = client
        .get(format!("{base}/v1/graph/{gid}/render?mode=bogus"))
        .send()
        .unwrap();
    assert_error(resp, StatusCode::BAD_REQUEST, "bad_request");

    // A missing graph is not found.
    let resp = client
        .get(format!("{base}/v1/graph/nonexistent/render"))
        .send()
        .unwrap();
    assert_error(resp, StatusCode::NOT_FOUND, "not_found");
}

#[test]
fn double_claim_conflicts() {
    let base = spawn_server();
    let client = Client::new();
    let graph: Value = post(
        &client,
        &base,
        "/v1/graph/create",
        "a",
        json!({"name": "g", "description": "d"}),
    )
    .json()
    .unwrap();
    let gid = graph["id"].as_str().unwrap();
    let node: Value = post(
        &client,
        &base,
        "/v1/node/add",
        "a",
        json!({"graph": gid, "name": "n", "content": {}}),
    )
    .json()
    .unwrap();
    let nid = node["id"].as_str().unwrap().to_string();

    let first = post(&client, &base, "/v1/node/claim", "a", json!({"node": nid}));
    assert_eq!(first.status(), StatusCode::OK);
    let second = post(&client, &base, "/v1/node/claim", "b", json!({"node": nid}));
    assert_error(second, StatusCode::CONFLICT, "conflict");
}

#[test]
fn cycle_is_unprocessable() {
    let base = spawn_server();
    let client = Client::new();
    let graph: Value = post(
        &client,
        &base,
        "/v1/graph/create",
        "a",
        json!({"name": "g", "description": "d"}),
    )
    .json()
    .unwrap();
    let gid = graph["id"].as_str().unwrap().to_string();

    let a: Value = post(
        &client,
        &base,
        "/v1/node/add",
        "a",
        json!({"graph": gid, "name": "a", "content": {"n": "a"}}),
    )
    .json()
    .unwrap();
    let b: Value = post(
        &client,
        &base,
        "/v1/node/add",
        "a",
        json!({"graph": gid, "name": "b", "content": {"n": "b"}}),
    )
    .json()
    .unwrap();
    let a = a["id"].as_str().unwrap().to_string();
    let b = b["id"].as_str().unwrap().to_string();

    let resp = post(
        &client,
        &base,
        "/v1/edge/add",
        "a",
        json!({"graph": gid, "from": a, "to": b}),
    );
    assert_eq!(resp.status(), StatusCode::OK);
    let resp = post(
        &client,
        &base,
        "/v1/edge/add",
        "a",
        json!({"graph": gid, "from": b, "to": a}),
    );
    assert_error(resp, StatusCode::UNPROCESSABLE_ENTITY, "cycle");
}

#[test]
fn clone_copies_prototype_nodes_into_target() {
    let base = spawn_server();
    let client = Client::new();

    // Source graph with one non-omega node, marked a prototype.
    let source: Value = post(
        &client,
        &base,
        "/v1/graph/create",
        "a",
        json!({"name": "src", "description": "d"}),
    )
    .json()
    .unwrap();
    let sid = source["id"].as_str().unwrap().to_string();
    post(
        &client,
        &base,
        "/v1/node/add",
        "a",
        json!({"graph": sid, "name": "task-1", "content": {"task": 1}}),
    );
    let resp = post(
        &client,
        &base,
        "/v1/graph/prototype",
        "a",
        json!({"id": sid}),
    );
    assert_eq!(resp.status(), StatusCode::OK);

    // Target graph starts with just its omega.
    let target: Value = post(
        &client,
        &base,
        "/v1/graph/create",
        "a",
        json!({"name": "dst", "description": "d"}),
    )
    .json()
    .unwrap();
    let tid = target["id"].as_str().unwrap().to_string();
    let omega = target["omega"].as_str().unwrap().to_string();

    // Clone the prototype into the target: 200 with a mapping of length 1.
    let resp = post(
        &client,
        &base,
        "/v1/graph/clone",
        "a",
        json!({"source": sid, "target": tid}),
    );
    assert_eq!(resp.status(), StatusCode::OK);
    let mapping: Value = resp.json().unwrap();
    let mapping = mapping
        .as_object()
        .expect("mapping should be a JSON object");
    assert_eq!(mapping.len(), 1, "one non-omega node cloned");

    // The target now has its omega plus the one cloned node.
    let nodes: Vec<Value> = client
        .get(format!("{base}/v1/graph/{tid}/nodes"))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(nodes.len(), 2, "target has omega plus the cloned node");
    let new_id = mapping.values().next().unwrap().as_str().unwrap();
    assert!(
        nodes.iter().any(|n| n["id"] == new_id),
        "the cloned node id should appear in the target's nodes"
    );
    assert!(
        nodes.iter().any(|n| n["id"] == omega),
        "the target omega should still be present"
    );
}

#[test]
fn clone_non_prototype_conflicts() {
    let base = spawn_server();
    let client = Client::new();

    let source: Value = post(
        &client,
        &base,
        "/v1/graph/create",
        "a",
        json!({"name": "src", "description": "d"}),
    )
    .json()
    .unwrap();
    let sid = source["id"].as_str().unwrap().to_string();
    let target: Value = post(
        &client,
        &base,
        "/v1/graph/create",
        "a",
        json!({"name": "dst", "description": "d"}),
    )
    .json()
    .unwrap();
    let tid = target["id"].as_str().unwrap().to_string();

    // Source is not a prototype: clone is rejected.
    let resp = post(
        &client,
        &base,
        "/v1/graph/clone",
        "a",
        json!({"source": sid, "target": tid}),
    );
    assert_error(resp, StatusCode::CONFLICT, "conflict");
}

#[test]
fn clone_without_actor_is_rejected() {
    let base = spawn_server();
    let resp = Client::new()
        .post(format!("{base}/v1/graph/clone"))
        .json(&json!({"source": "a", "target": "b"}))
        .send()
        .unwrap();
    assert_error(resp, StatusCode::BAD_REQUEST, "actor_required");
}

#[test]
fn graphs_prototype_filter() {
    let base = spawn_server();
    let client = Client::new();

    let graph: Value = post(
        &client,
        &base,
        "/v1/graph/create",
        "a",
        json!({"name": "g1", "description": "d"}),
    )
    .json()
    .unwrap();
    let gid = graph["id"].as_str().unwrap().to_string();
    post(
        &client,
        &base,
        "/v1/graph/create",
        "a",
        json!({"name": "g2", "description": "d"}),
    );

    // Without the filter, both graphs come back.
    let all: Vec<Value> = client
        .get(format!("{base}/v1/graphs"))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(all.len(), 2, "unfiltered list should return both graphs");

    // Before marking, the prototype filter is empty.
    let protos: Vec<Value> = client
        .get(format!("{base}/v1/graphs?prototype=true"))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(protos.len(), 0, "no prototype marked yet");

    // Mark the graph as a prototype; it now shows up under the filter.
    let resp = post(
        &client,
        &base,
        "/v1/graph/prototype",
        "a",
        json!({"id": gid}),
    );
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = resp.json().unwrap();
    assert_eq!(body["ok"], true);

    let protos: Vec<Value> = client
        .get(format!("{base}/v1/graphs?prototype=true"))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(
        protos.len(),
        1,
        "prototype filter should return the marked graph"
    );
    assert_eq!(protos[0]["id"], gid);

    // Unmarking removes it from the filter again.
    let resp = post(
        &client,
        &base,
        "/v1/graph/unprototype",
        "a",
        json!({"id": gid}),
    );
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = resp.json().unwrap();
    assert_eq!(body["ok"], true);

    let protos: Vec<Value> = client
        .get(format!("{base}/v1/graphs?prototype=true"))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(
        protos.len(),
        0,
        "unmarked graph should drop out of the prototype filter"
    );

    // A mutation without the actor header is rejected.
    let resp = client
        .post(format!("{base}/v1/graph/prototype"))
        .json(&json!({"id": gid}))
        .send()
        .unwrap();
    assert_error(resp, StatusCode::BAD_REQUEST, "actor_required");
}

#[test]
fn claim_next_returns_ready_node_then_no_content() {
    let base = spawn_server();
    let client = Client::new();

    let graph: Value = post(
        &client,
        &base,
        "/v1/graph/create",
        "a",
        json!({"name": "g", "description": "d"}),
    )
    .json()
    .unwrap();
    let gid = graph["id"].as_str().unwrap().to_string();
    let omega = graph["omega"].as_str().unwrap().to_string();

    // One node depending on omega is the ready frontier while open.
    let node: Value = post(
        &client,
        &base,
        "/v1/node/add",
        "a",
        json!({"graph": gid, "name": "task-1", "content": {"task": 1}}),
    )
    .json()
    .unwrap();
    let nid = node["id"].as_str().unwrap().to_string();
    let resp = post(
        &client,
        &base,
        "/v1/edge/add",
        "a",
        json!({"graph": gid, "from": nid, "to": omega}),
    );
    assert_eq!(resp.status(), StatusCode::OK);

    // First claim-next: 200 with the claimed node.
    let resp = post(
        &client,
        &base,
        "/v1/node/claim-next",
        "a",
        json!({"graph": gid}),
    );
    assert_eq!(resp.status(), StatusCode::OK);
    let claimed: Value = resp.json().unwrap();
    assert_eq!(claimed["id"], nid);
    assert_eq!(claimed["status"], "claimed");

    // Nothing else is ready (omega waits on the still-open node): 204, empty body.
    let resp = post(
        &client,
        &base,
        "/v1/node/claim-next",
        "a",
        json!({"graph": gid}),
    );
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);
    assert!(
        resp.text().unwrap().is_empty(),
        "204 should have an empty body"
    );

    // A mutation without the actor header is rejected.
    let resp = client
        .post(format!("{base}/v1/node/claim-next"))
        .json(&json!({"graph": gid}))
        .send()
        .unwrap();
    assert_error(resp, StatusCode::BAD_REQUEST, "actor_required");
}

#[test]
fn claim_next_wait_times_out_with_no_content() {
    let base = spawn_server();
    let client = Client::new();

    // A graph whose only ready node is omega — nothing else claimable, and omega
    // is not returned until its predecessors close. With no ready non-omega node
    // and a fresh graph, the first ready node is omega itself, which claim-next
    // will claim; so add one open node that gates omega and claim it away first.
    let graph: Value = post(
        &client,
        &base,
        "/v1/graph/create",
        "a",
        json!({"name": "g", "description": "d"}),
    )
    .json()
    .unwrap();
    let gid = graph["id"].as_str().unwrap().to_string();
    let omega = graph["omega"].as_str().unwrap().to_string();

    let node: Value = post(
        &client,
        &base,
        "/v1/node/add",
        "a",
        json!({"graph": gid, "name": "task-1", "content": {}}),
    )
    .json()
    .unwrap();
    let nid = node["id"].as_str().unwrap().to_string();
    let resp = post(
        &client,
        &base,
        "/v1/edge/add",
        "a",
        json!({"graph": gid, "from": nid, "to": omega}),
    );
    assert_eq!(resp.status(), StatusCode::OK);

    // Claim the one ready node; now nothing is ready (omega gated by the open node).
    let resp = post(
        &client,
        &base,
        "/v1/node/claim-next",
        "a",
        json!({"graph": gid}),
    );
    assert_eq!(resp.status(), StatusCode::OK);

    // A bounded wait with nothing ready returns 204 after roughly the wait.
    let start = std::time::Instant::now();
    let resp = post(
        &client,
        &base,
        "/v1/node/claim-next?wait=0.3",
        "a",
        json!({"graph": gid}),
    );
    let elapsed = start.elapsed();
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);
    assert!(
        resp.text().unwrap().is_empty(),
        "204 should have an empty body"
    );
    assert!(
        elapsed >= std::time::Duration::from_millis(250),
        "should have waited ~0.3s, waited {elapsed:?}"
    );
    assert!(
        elapsed < std::time::Duration::from_secs(2),
        "should not overshoot the wait, waited {elapsed:?}"
    );
}

#[test]
fn claim_next_wait_wakes_on_mutation() {
    let base = spawn_server();
    let client = Client::new();

    // Two nodes: `b` gates `a` (a→b), and `b` gates omega (b→omega). While both
    // are open, `a` is the only ready node. Claim it away so nothing is ready,
    // then close it from a background thread to make `b` ready.
    let graph: Value = post(
        &client,
        &base,
        "/v1/graph/create",
        "a",
        json!({"name": "g", "description": "d"}),
    )
    .json()
    .unwrap();
    let gid = graph["id"].as_str().unwrap().to_string();
    let omega = graph["omega"].as_str().unwrap().to_string();

    let a: Value = post(
        &client,
        &base,
        "/v1/node/add",
        "a",
        json!({"graph": gid, "name": "a", "content": {}}),
    )
    .json()
    .unwrap();
    let b: Value = post(
        &client,
        &base,
        "/v1/node/add",
        "a",
        json!({"graph": gid, "name": "b", "content": {}}),
    )
    .json()
    .unwrap();
    let aid = a["id"].as_str().unwrap().to_string();
    let bid = b["id"].as_str().unwrap().to_string();

    // a depends on b, b depends on omega: a is the sole ready node while open.
    post(
        &client,
        &base,
        "/v1/edge/add",
        "a",
        json!({"graph": gid, "from": aid, "to": bid}),
    );
    post(
        &client,
        &base,
        "/v1/edge/add",
        "a",
        json!({"graph": gid, "from": bid, "to": omega}),
    );

    // Claim a. Now nothing is ready until a closes and b becomes the frontier.
    let claimed: Value = post(
        &client,
        &base,
        "/v1/node/claim-next",
        "a",
        json!({"graph": gid}),
    )
    .json()
    .unwrap();
    assert_eq!(claimed["id"], aid);

    // Background thread: after a short delay, close a so b becomes ready.
    let bg_base = base.clone();
    let bg_gid = gid.clone();
    let bg_aid = aid.clone();
    let waker = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(300));
        let client = Client::new();
        post(
            &client,
            &bg_base,
            "/v1/node/close",
            "a",
            json!({"node": bg_aid, "resolution": "done"}),
        );
        let _ = bg_gid; // graph id captured for clarity
    });

    // Long-poll with a generous wait; the mutation should wake us well before it.
    let start = std::time::Instant::now();
    let resp = post(
        &client,
        &base,
        "/v1/node/claim-next?wait=5",
        "a",
        json!({"graph": gid}),
    );
    let elapsed = start.elapsed();
    assert_eq!(resp.status(), StatusCode::OK);
    let claimed: Value = resp.json().unwrap();
    assert_eq!(
        claimed["id"], bid,
        "the newly-ready node b should be claimed"
    );
    assert_eq!(claimed["status"], "claimed");
    assert!(
        elapsed < std::time::Duration::from_secs(3),
        "wake should be well before the 5s deadline, took {elapsed:?}"
    );

    waker.join().unwrap();
}

#[test]
fn import_creates_graph_with_nodes_and_edges() {
    let base = spawn_server();
    let client = Client::new();

    let resp = post(
        &client,
        &base,
        "/v1/graph/import",
        "a",
        json!({
            "name": "g",
            "description": "d",
            "nodes": [
                {"name": "a", "content": {"task": "a"}},
                {"name": "b", "content": {"task": "b"}},
            ],
            "edges": [
                {"from": "a", "to": "b"},
                {"from": "b", "to": "omega"},
            ],
        }),
    );
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = resp.json().unwrap();

    let gid = body["graph"]["id"]
        .as_str()
        .expect("graph id present")
        .to_string();
    assert!(body["ids"]["a"].as_str().is_some_and(|s| !s.is_empty()));
    assert!(body["ids"]["b"].as_str().is_some_and(|s| !s.is_empty()));
    assert!(body["ids"]["omega"].as_str().is_some_and(|s| !s.is_empty()));

    // The graph's nodes carry the imported names.
    let nodes: Vec<Value> = client
        .get(format!("{base}/v1/graph/{gid}/nodes"))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert!(
        nodes.iter().any(|n| n["name"] == "a"),
        "node a present by name"
    );
    assert!(
        nodes.iter().any(|n| n["name"] == "b"),
        "node b present by name"
    );
}

#[test]
fn heartbeat_extends_a_claimed_node() {
    let base = spawn_server();
    let client = Client::new();

    let graph: Value = post(
        &client,
        &base,
        "/v1/graph/create",
        "a",
        json!({"name": "g", "description": "d"}),
    )
    .json()
    .unwrap();
    let gid = graph["id"].as_str().unwrap().to_string();
    let node: Value = post(
        &client,
        &base,
        "/v1/node/add",
        "a",
        json!({"graph": gid, "name": "n", "content": {}}),
    )
    .json()
    .unwrap();
    let nid = node["id"].as_str().unwrap().to_string();

    // A heartbeat on a claimed node succeeds.
    let resp = post(&client, &base, "/v1/node/claim", "a", json!({"node": nid}));
    assert_eq!(resp.status(), StatusCode::OK);
    let resp = post(
        &client,
        &base,
        "/v1/node/heartbeat",
        "a",
        json!({"node": nid}),
    );
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = resp.json().unwrap();
    assert_eq!(body["ok"], true);

    // A heartbeat on a node that is not claimed conflicts.
    let other: Value = post(
        &client,
        &base,
        "/v1/node/add",
        "a",
        json!({"graph": gid, "name": "m", "content": {}}),
    )
    .json()
    .unwrap();
    let oid = other["id"].as_str().unwrap().to_string();
    let resp = post(
        &client,
        &base,
        "/v1/node/heartbeat",
        "a",
        json!({"node": oid}),
    );
    assert_error(resp, StatusCode::CONFLICT, "conflict");

    // No actor header is rejected.
    let resp = client
        .post(format!("{base}/v1/node/heartbeat"))
        .json(&json!({"node": nid}))
        .send()
        .unwrap();
    assert_error(resp, StatusCode::BAD_REQUEST, "actor_required");
}

#[test]
fn reclaim_stale_reports_zero_when_nothing_expired() {
    let base = spawn_server();
    let client = Client::new();

    let graph: Value = post(
        &client,
        &base,
        "/v1/graph/create",
        "a",
        json!({"name": "g", "description": "d"}),
    )
    .json()
    .unwrap();
    let gid = graph["id"].as_str().unwrap().to_string();

    let resp = post(
        &client,
        &base,
        "/v1/graph/reclaim-stale",
        "a",
        json!({"graph": gid}),
    );
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = resp.json().unwrap();
    assert_eq!(body["reclaimed"], 0);
}

#[test]
fn admin_checkpoint_is_ok_without_actor() {
    let base = spawn_server();
    let resp = Client::new()
        .post(format!("{base}/v1/admin/checkpoint"))
        .send()
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = resp.json().unwrap();
    assert_eq!(body["ok"], true);
}

#[test]
fn events_stream_emits_initial_snapshot() {
    use std::io::{BufRead, BufReader};

    let base = spawn_server();
    let client = Client::new();

    let graph: Value = post(
        &client,
        &base,
        "/v1/graph/create",
        "a",
        json!({"name": "g", "description": "d"}),
    )
    .json()
    .unwrap();
    let gid = graph["id"].as_str().unwrap().to_string();

    let resp = client
        .get(format!("{base}/v1/graph/{gid}/events"))
        .send()
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let ct = resp
        .headers()
        .get("content-type")
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(
        ct.starts_with("text/event-stream"),
        "unexpected content-type {ct}"
    );

    // Read the first `data:` line, parse it, then drop the connection.
    let mut reader = BufReader::new(resp);
    let data;
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line).unwrap();
        assert!(n > 0, "stream closed before a data line");
        if let Some(rest) = line.strip_prefix("data:") {
            data = rest.trim().to_string();
            break;
        }
    }
    let snapshot: Value = serde_json::from_str(&data).unwrap();
    assert!(
        snapshot["ready"].is_array(),
        "snapshot carries a ready array"
    );
    assert!(
        snapshot["status"]["status"].is_string(),
        "snapshot carries the graph status"
    );
}

#[test]
fn log_read_applies_since_limit_and_kind_and_last_event_id() {
    let base = spawn_server();
    let client = Client::new();

    let graph: Value = post(
        &client,
        &base,
        "/v1/graph/create",
        "a",
        json!({"name": "g", "description": "d"}),
    )
    .json()
    .unwrap();
    let gid = graph["id"].as_str().unwrap().to_string();
    let node: Value = post(
        &client,
        &base,
        "/v1/node/add",
        "a",
        json!({"graph": gid, "name": "t", "content": {}}),
    )
    .json()
    .unwrap();
    let nid = node["id"].as_str().unwrap().to_string();
    post(
        &client,
        &base,
        "/v1/edge/add",
        "a",
        json!({"graph": gid, "from": nid, "to": graph["omega"]}),
    );
    // Backlog: graph_created(0), node_added(1, omega), node_added(2, t), edge_added(3).
    let full: Vec<Value> = client
        .get(format!("{base}/v1/graph/{gid}/log"))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(full.len(), 4);

    // since: seq strictly greater than the cursor.
    let after1: Vec<Value> = client
        .get(format!("{base}/v1/graph/{gid}/log?since=1"))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(
        after1
            .iter()
            .map(|e| e["seq"].as_i64().unwrap())
            .collect::<Vec<_>>(),
        vec![2, 3]
    );

    // limit: oldest first, bounded.
    let first2: Vec<Value> = client
        .get(format!("{base}/v1/graph/{gid}/log?limit=2"))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(
        first2
            .iter()
            .map(|e| e["seq"].as_i64().unwrap())
            .collect::<Vec<_>>(),
        vec![0, 1]
    );

    // kind: repeatable OR filter.
    let adds: Vec<Value> = client
        .get(format!(
            "{base}/v1/graph/{gid}/log?kind=node_added&kind=edge_added"
        ))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(
        adds.iter()
            .map(|e| e["kind"].as_str().unwrap())
            .collect::<Vec<_>>(),
        vec!["node_added", "node_added", "edge_added"]
    );

    // Last-Event-ID header seeds `since` when no since param is given.
    let resumed: Vec<Value> = client
        .get(format!("{base}/v1/graph/{gid}/log"))
        .header("Last-Event-ID", "2")
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(
        resumed
            .iter()
            .map(|e| e["seq"].as_i64().unwrap())
            .collect::<Vec<_>>(),
        vec![3]
    );

    // A bad since is a 400.
    let bad = client
        .get(format!("{base}/v1/graph/{gid}/log?since=abc"))
        .send()
        .unwrap();
    assert_error(bad, StatusCode::BAD_REQUEST, "bad_request");
}

#[test]
fn log_follow_replays_backlog_then_tails_new_entries() {
    use std::io::{BufRead, BufReader};
    use std::sync::mpsc;
    use std::time::Duration;

    let base = spawn_server();
    let client = Client::new();

    let graph: Value = post(
        &client,
        &base,
        "/v1/graph/create",
        "a",
        json!({"name": "g", "description": "d"}),
    )
    .json()
    .unwrap();
    let gid = graph["id"].as_str().unwrap().to_string();
    // Backlog node_added events: omega(seq 1) + this one(seq 2).
    post(
        &client,
        &base,
        "/v1/node/add",
        "a",
        json!({"graph": gid, "name": "t1", "content": {}}),
    );

    // Follow the graph log, filtered to node_added, in a reader thread.
    let (tx, rx) = mpsc::channel::<(Option<String>, Value)>();
    let url = format!("{base}/v1/graph/{gid}/log?follow=true&kind=node_added");
    // Detached: the reader blocks on the live stream forever; the test process
    // reaps it on exit. Joining would deadlock waiting for an event that the
    // filter never produces after the last assertion.
    std::thread::spawn(move || {
        let resp = Client::new().get(url).send().unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let mut buf = BufReader::new(resp);
        let mut cur_id: Option<String> = None;
        loop {
            let mut line = String::new();
            if buf.read_line(&mut line).unwrap() == 0 {
                break;
            }
            if let Some(r) = line.strip_prefix("id:") {
                cur_id = Some(r.trim().to_string());
            } else if let Some(r) = line.strip_prefix("data:") {
                let v: Value = serde_json::from_str(r.trim()).unwrap();
                if tx.send((cur_id.clone(), v)).is_err() {
                    break;
                }
            }
        }
    });

    // Two backlog events, each carrying its seq as the SSE id.
    let (id1, e1) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let (id2, e2) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(e1["kind"], "node_added");
    assert_eq!(e2["kind"], "node_added");
    assert_eq!(id1.unwrap(), e1["seq"].as_i64().unwrap().to_string());
    assert_eq!(id2.unwrap(), e2["seq"].as_i64().unwrap().to_string());

    // A new node after connect is tailed live.
    post(
        &client,
        &base,
        "/v1/node/add",
        "a",
        json!({"graph": gid, "name": "t2", "content": {}}),
    );
    let (id3, e3) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(e3["kind"], "node_added");
    assert!(
        e3["seq"].as_i64().unwrap() > e2["seq"].as_i64().unwrap(),
        "tailed seq advances"
    );
    assert_eq!(id3.unwrap(), e3["seq"].as_i64().unwrap().to_string());
}

#[test]
fn add_note_returns_entry_and_reads_filter_by_topic() {
    let base = spawn_server();
    let client = Client::new();

    let graph: Value = post(
        &client,
        &base,
        "/v1/graph/create",
        "a",
        json!({"name": "g", "description": "d"}),
    )
    .json()
    .unwrap();
    let gid = graph["id"].as_str().unwrap().to_string();

    let node: Value = post(
        &client,
        &base,
        "/v1/node/add",
        "a",
        json!({"graph": gid, "name": "task-1", "content": {"task": 1}}),
    )
    .json()
    .unwrap();
    let nid = node["id"].as_str().unwrap().to_string();

    // Add a note: the response is the appended log entry.
    let resp = post(
        &client,
        &base,
        "/v1/node/add-note",
        "opr",
        json!({"node": nid, "topic": "deviation", "data": {"why": "slow"}}),
    );
    assert_eq!(resp.status(), StatusCode::OK);
    let entry: Value = resp.json().unwrap();
    assert_eq!(entry["actor"], "opr");
    assert_eq!(entry["kind"], "note");
    assert_eq!(entry["topic"], "deviation");
    assert_eq!(entry["data"]["why"], "slow");

    // A second note under a different topic.
    let resp = post(
        &client,
        &base,
        "/v1/node/add-note",
        "opr",
        json!({"node": nid, "topic": "review", "data": {"ok": true}}),
    );
    assert_eq!(resp.status(), StatusCode::OK);

    // Node notes, unfiltered: both notes.
    let notes: Vec<Value> = client
        .get(format!("{base}/v1/node/{nid}/notes"))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(notes.len(), 2);

    // Filter to a matching topic: one note.
    let notes: Vec<Value> = client
        .get(format!("{base}/v1/node/{nid}/notes?topic=deviation"))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0]["topic"], "deviation");

    // A non-matching topic: empty.
    let notes: Vec<Value> = client
        .get(format!("{base}/v1/node/{nid}/notes?topic=nope"))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert!(notes.is_empty());

    // An empty topic query means no filter: both notes.
    let notes: Vec<Value> = client
        .get(format!("{base}/v1/node/{nid}/notes?topic="))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(notes.len(), 2);
}

#[test]
fn graph_note_add_and_read_are_owner_local() {
    let base = spawn_server();
    let client = Client::new();

    let graph: Value = post(
        &client,
        &base,
        "/v1/graph/create",
        "a",
        json!({"name": "g", "description": "d"}),
    )
    .json()
    .unwrap();
    let gid = graph["id"].as_str().unwrap().to_string();

    let resp = post(
        &client,
        &base,
        "/v1/graph/add-note",
        "opr",
        json!({"graph": gid, "topic": "decision", "data": {"why": "shared context"}}),
    );
    assert_eq!(resp.status(), StatusCode::OK);
    let entry: Value = resp.json().unwrap();
    assert_eq!(entry["actor"], "opr");
    assert_eq!(entry["kind"], "note");
    assert_eq!(entry["topic"], "decision");

    let notes: Vec<Value> = client
        .get(format!("{base}/v1/graph/{gid}/notes?topic=decision"))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0]["data"]["why"], "shared context");

    let node_groups: Vec<Value> = client
        .get(format!("{base}/v1/graph/{gid}/node-notes"))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert!(node_groups.is_empty(), "a graph note is not a node note");
}

#[test]
fn graph_node_notes_groups_by_node() {
    let base = spawn_server();
    let client = Client::new();

    let graph: Value = post(
        &client,
        &base,
        "/v1/graph/create",
        "a",
        json!({"name": "g", "description": "d"}),
    )
    .json()
    .unwrap();
    let gid = graph["id"].as_str().unwrap().to_string();

    let node: Value = post(
        &client,
        &base,
        "/v1/node/add",
        "a",
        json!({"graph": gid, "name": "task-1", "content": {}}),
    )
    .json()
    .unwrap();
    let nid = node["id"].as_str().unwrap().to_string();

    post(
        &client,
        &base,
        "/v1/node/add-note",
        "opr",
        json!({"node": nid, "topic": "t", "data": {"n": 1}}),
    );

    let groups: Vec<Value> = client
        .get(format!("{base}/v1/graph/{gid}/node-notes"))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0]["node"], nid);
    assert_eq!(groups[0]["name"], "task-1");
    let notes = groups[0]["notes"].as_array().unwrap();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0]["topic"], "t");

    // A non-matching topic filter drops the group.
    let groups: Vec<Value> = client
        .get(format!("{base}/v1/graph/{gid}/node-notes?topic=nope"))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert!(groups.is_empty());
}

#[test]
fn graph_add_note_rejects_sealed_graph_and_invalid_topic() {
    let base = spawn_server();
    let client = Client::new();
    let graph: Value = post(
        &client,
        &base,
        "/v1/graph/create",
        "a",
        json!({"name": "g", "description": "d"}),
    )
    .json()
    .unwrap();
    let gid = graph["id"].as_str().unwrap().to_string();

    let resp = post(
        &client,
        &base,
        "/v1/graph/add-note",
        "opr",
        json!({"graph": gid, "topic": "", "data": {}}),
    );
    assert_error(resp, StatusCode::BAD_REQUEST, "invalid_topic");

    assert_eq!(
        post(&client, &base, "/v1/graph/seal", "a", json!({"id": gid})).status(),
        StatusCode::OK
    );
    let resp = post(
        &client,
        &base,
        "/v1/graph/add-note",
        "opr",
        json!({"graph": gid, "topic": "t", "data": {}}),
    );
    assert_error(resp, StatusCode::CONFLICT, "sealed");
}

#[test]
fn add_note_on_sealed_graph_is_conflict() {
    let base = spawn_server();
    let client = Client::new();

    let graph: Value = post(
        &client,
        &base,
        "/v1/graph/create",
        "a",
        json!({"name": "g", "description": "d"}),
    )
    .json()
    .unwrap();
    let gid = graph["id"].as_str().unwrap().to_string();

    let node: Value = post(
        &client,
        &base,
        "/v1/node/add",
        "a",
        json!({"graph": gid, "name": "task-1", "content": {}}),
    )
    .json()
    .unwrap();
    let nid = node["id"].as_str().unwrap().to_string();

    let resp = post(&client, &base, "/v1/graph/seal", "a", json!({"id": gid}));
    assert_eq!(resp.status(), StatusCode::OK);

    let resp = post(
        &client,
        &base,
        "/v1/node/add-note",
        "opr",
        json!({"node": nid, "topic": "t", "data": {}}),
    );
    assert_error(resp, StatusCode::CONFLICT, "sealed");
}

#[test]
fn add_note_with_empty_topic_is_bad_request() {
    let base = spawn_server();
    let client = Client::new();

    let graph: Value = post(
        &client,
        &base,
        "/v1/graph/create",
        "a",
        json!({"name": "g", "description": "d"}),
    )
    .json()
    .unwrap();
    let gid = graph["id"].as_str().unwrap().to_string();

    let node: Value = post(
        &client,
        &base,
        "/v1/node/add",
        "a",
        json!({"graph": gid, "name": "task-1", "content": {}}),
    )
    .json()
    .unwrap();
    let nid = node["id"].as_str().unwrap().to_string();

    let resp = post(
        &client,
        &base,
        "/v1/node/add-note",
        "opr",
        json!({"node": nid, "topic": "", "data": {}}),
    );
    assert_error(resp, StatusCode::BAD_REQUEST, "invalid_topic");
}
