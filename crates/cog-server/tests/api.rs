//! Integration tests: drive the router over real HTTP against an in-memory store.
//!
//! Each test spawns a fresh server on an ephemeral port in a background thread
//! (its own tokio runtime) and hits it with a blocking reqwest client.

use std::sync::{Arc, Mutex};

use cog_store::Store;
use reqwest::blocking::Client;
use reqwest::StatusCode;
use serde_json::{json, Value};

/// Start a server over a fresh in-memory store; return its base URL.
fn spawn_server() -> String {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async move {
            let state = Arc::new(Mutex::new(Store::open_in_memory().unwrap()));
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            tx.send(listener.local_addr().unwrap()).unwrap();
            cog_server::serve(listener, state).await.unwrap();
        });
    });
    format!("http://{}", rx.recv().unwrap())
}

/// POST a mutation with the given actor header and JSON body.
fn post(client: &Client, base: &str, path: &str, actor: &str, body: Value) -> reqwest::blocking::Response {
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
    let resp = Client::new().get(format!("{base}/v1/health")).send().unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = resp.json().unwrap();
    assert_eq!(body["status"], "ok");
    assert!(body["version"].is_string());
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

    let graph: Value = post(&client, &base, "/v1/graph/create", "a", json!({"name": "g", "description": "d"}))
        .json()
        .unwrap();
    let gid = graph["id"].as_str().unwrap().to_string();
    let omega = graph["omega"].as_str().unwrap().to_string();

    let node: Value = post(&client, &base, "/v1/node/add", "a", json!({"graph": gid, "name": "task-1", "content": {"task": 1}}))
        .json()
        .unwrap();
    let nid = node["id"].as_str().unwrap().to_string();
    assert_eq!(node["name"], "task-1");

    // Node depends on omega: it is the ready frontier while open.
    let resp = post(&client, &base, "/v1/edge/add", "a", json!({"graph": gid, "from": nid, "to": omega}));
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

    let resp = post(&client, &base, "/v1/node/close", "a", json!({"node": nid, "resolution": "done"}));
    assert_eq!(resp.status(), StatusCode::OK);

    // The node is now closed; omega becomes the frontier.
    let node: Value = client.get(format!("{base}/v1/node/{nid}")).send().unwrap().json().unwrap();
    assert_eq!(node["status"], "done");

    let ready: Vec<String> = client
        .get(format!("{base}/v1/graph/{gid}/ready"))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert!(ready.contains(&omega), "omega should be ready once its predecessor closes");

    let state: Value = client.get(format!("{base}/v1/graph/{gid}/status")).send().unwrap().json().unwrap();
    assert!(state["status"].is_string());
    assert_eq!(state["sealed"], false);
}

#[test]
fn close_with_output_shows_on_node() {
    let base = spawn_server();
    let client = Client::new();

    let graph: Value = post(&client, &base, "/v1/graph/create", "a", json!({"name": "g", "description": "d"}))
        .json()
        .unwrap();
    let gid = graph["id"].as_str().unwrap().to_string();

    let node: Value = post(&client, &base, "/v1/node/add", "a", json!({"graph": gid, "name": "n", "content": {}}))
        .json()
        .unwrap();
    let nid = node["id"].as_str().unwrap().to_string();

    // Close with an output; the node then carries it.
    let resp = post(&client, &base, "/v1/node/claim", "a", json!({"node": nid}));
    assert_eq!(resp.status(), StatusCode::OK);
    let resp = post(&client, &base, "/v1/node/close", "a", json!({"node": nid, "resolution": "done", "output": {"result": 42}}));
    assert_eq!(resp.status(), StatusCode::OK);

    let node: Value = client.get(format!("{base}/v1/node/{nid}")).send().unwrap().json().unwrap();
    assert_eq!(node["status"], "done");
    assert_eq!(node["output"], json!({"result": 42}));
}

#[test]
fn node_inputs_returns_predecessor_outputs() {
    let base = spawn_server();
    let client = Client::new();

    // a -> c, b -> c. Close a with an output; b stays open (null output).
    let graph: Value = post(&client, &base, "/v1/graph/create", "a", json!({"name": "g", "description": "d"}))
        .json()
        .unwrap();
    let gid = graph["id"].as_str().unwrap().to_string();

    let a: Value = post(&client, &base, "/v1/node/add", "a", json!({"graph": gid, "name": "a", "content": {}}))
        .json()
        .unwrap();
    let b: Value = post(&client, &base, "/v1/node/add", "a", json!({"graph": gid, "name": "b", "content": {}}))
        .json()
        .unwrap();
    let c: Value = post(&client, &base, "/v1/node/add", "a", json!({"graph": gid, "name": "c", "content": {}}))
        .json()
        .unwrap();
    let aid = a["id"].as_str().unwrap().to_string();
    let bid = b["id"].as_str().unwrap().to_string();
    let cid = c["id"].as_str().unwrap().to_string();

    post(&client, &base, "/v1/edge/add", "a", json!({"graph": gid, "from": aid, "to": cid}));
    post(&client, &base, "/v1/edge/add", "a", json!({"graph": gid, "from": bid, "to": cid}));

    // Close a with an output; leave b open.
    post(&client, &base, "/v1/node/claim", "a", json!({"node": aid}));
    let resp = post(&client, &base, "/v1/node/close", "a", json!({"node": aid, "resolution": "done", "output": {"from": "a"}}));
    assert_eq!(resp.status(), StatusCode::OK);

    let inputs: Vec<Value> = client
        .get(format!("{base}/v1/node/{cid}/inputs"))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(inputs.len(), 2, "c has two predecessors");
    let a_in = inputs.iter().find(|i| i["node"] == aid).expect("a is a predecessor");
    assert_eq!(a_in["name"], "a");
    assert_eq!(a_in["output"], json!({"from": "a"}));
    let b_in = inputs.iter().find(|i| i["node"] == bid).expect("b is a predecessor");
    assert_eq!(b_in["name"], "b");
    assert_eq!(b_in["output"], Value::Null);
}

#[test]
fn claim_next_with_inputs_bundles_predecessor_output() {
    let base = spawn_server();
    let client = Client::new();

    // p -> q, p -> omega. Close p with an output; q is then the ready frontier.
    let graph: Value = post(&client, &base, "/v1/graph/create", "a", json!({"name": "g", "description": "d"}))
        .json()
        .unwrap();
    let gid = graph["id"].as_str().unwrap().to_string();
    let omega = graph["omega"].as_str().unwrap().to_string();

    let p: Value = post(&client, &base, "/v1/node/add", "a", json!({"graph": gid, "name": "p", "content": {}}))
        .json()
        .unwrap();
    let q: Value = post(&client, &base, "/v1/node/add", "a", json!({"graph": gid, "name": "q", "content": {}}))
        .json()
        .unwrap();
    let pid = p["id"].as_str().unwrap().to_string();
    let qid = q["id"].as_str().unwrap().to_string();

    post(&client, &base, "/v1/edge/add", "a", json!({"graph": gid, "from": pid, "to": qid}));
    post(&client, &base, "/v1/edge/add", "a", json!({"graph": gid, "from": qid, "to": omega}));

    // Claim and close p with an output; q becomes ready.
    post(&client, &base, "/v1/node/claim", "a", json!({"node": pid}));
    let resp = post(&client, &base, "/v1/node/close", "a", json!({"node": pid, "resolution": "done", "output": {"from": "p"}}));
    assert_eq!(resp.status(), StatusCode::OK);

    // With the flag: 200 with {node, inputs}, carrying p's output.
    let resp = post(&client, &base, "/v1/node/claim-next?with_inputs=true", "a", json!({"graph": gid}));
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = resp.json().unwrap();
    assert_eq!(body["node"]["id"], qid);
    assert_eq!(body["node"]["status"], "claimed");
    let inputs = body["inputs"].as_array().expect("inputs is an array");
    assert_eq!(inputs.len(), 1);
    assert_eq!(inputs[0]["node"], pid);
    assert_eq!(inputs[0]["output"], json!({"from": "p"}));

    // Release q so it is claimable again for the without-flag check.
    let resp = post(&client, &base, "/v1/node/release", "a", json!({"node": qid}));
    assert_eq!(resp.status(), StatusCode::OK);

    // Without the flag: the bare node, no top-level "inputs" key.
    let resp = post(&client, &base, "/v1/node/claim-next", "a", json!({"graph": gid}));
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = resp.json().unwrap();
    assert_eq!(body["id"], qid, "response is the bare node object");
    assert!(body.get("inputs").is_none(), "no bundle without the flag");
    assert!(body.get("node").is_none(), "no wrapper without the flag");
}

#[test]
fn render_returns_text_in_both_modes() {
    let base = spawn_server();
    let client = Client::new();

    let graph: Value = post(&client, &base, "/v1/graph/create", "a", json!({"name": "g", "description": "d"}))
        .json()
        .unwrap();
    let gid = graph["id"].as_str().unwrap().to_string();
    let omega = graph["omega"].as_str().unwrap().to_string();

    let node: Value = post(&client, &base, "/v1/node/add", "a", json!({"graph": gid, "name": "task-1", "content": {"task": 1}}))
        .json()
        .unwrap();
    let nid = node["id"].as_str().unwrap().to_string();

    let resp = post(&client, &base, "/v1/edge/add", "a", json!({"graph": gid, "from": nid, "to": omega}));
    assert_eq!(resp.status(), StatusCode::OK);

    // Mermaid mode: a flowchart mentioning the omega node.
    let resp = client.get(format!("{base}/v1/graph/{gid}/render?mode=mermaid")).send().unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = resp.json().unwrap();
    assert_eq!(body["mode"], "mermaid");
    let text = body["text"].as_str().unwrap();
    assert!(text.contains("graph TD"), "mermaid text should contain the flowchart header");
    assert!(text.contains(&omega), "mermaid text should mention the omega id");

    // Default mode is ascii.
    let resp = client.get(format!("{base}/v1/graph/{gid}/render")).send().unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = resp.json().unwrap();
    assert_eq!(body["mode"], "ascii");
    assert!(body["text"].as_str().is_some_and(|s| !s.is_empty()));

    // An unrecognized mode is rejected.
    let resp = client.get(format!("{base}/v1/graph/{gid}/render?mode=bogus")).send().unwrap();
    assert_error(resp, StatusCode::BAD_REQUEST, "bad_request");

    // A missing graph is not found.
    let resp = client.get(format!("{base}/v1/graph/nonexistent/render")).send().unwrap();
    assert_error(resp, StatusCode::NOT_FOUND, "not_found");
}

#[test]
fn double_claim_conflicts() {
    let base = spawn_server();
    let client = Client::new();
    let graph: Value = post(&client, &base, "/v1/graph/create", "a", json!({"name": "g", "description": "d"}))
        .json()
        .unwrap();
    let gid = graph["id"].as_str().unwrap();
    let node: Value = post(&client, &base, "/v1/node/add", "a", json!({"graph": gid, "name": "n", "content": {}}))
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
    let graph: Value = post(&client, &base, "/v1/graph/create", "a", json!({"name": "g", "description": "d"}))
        .json()
        .unwrap();
    let gid = graph["id"].as_str().unwrap().to_string();

    let a: Value = post(&client, &base, "/v1/node/add", "a", json!({"graph": gid, "name": "a", "content": {"n": "a"}}))
        .json()
        .unwrap();
    let b: Value = post(&client, &base, "/v1/node/add", "a", json!({"graph": gid, "name": "b", "content": {"n": "b"}}))
        .json()
        .unwrap();
    let a = a["id"].as_str().unwrap().to_string();
    let b = b["id"].as_str().unwrap().to_string();

    let resp = post(&client, &base, "/v1/edge/add", "a", json!({"graph": gid, "from": a, "to": b}));
    assert_eq!(resp.status(), StatusCode::OK);
    let resp = post(&client, &base, "/v1/edge/add", "a", json!({"graph": gid, "from": b, "to": a}));
    assert_error(resp, StatusCode::UNPROCESSABLE_ENTITY, "cycle");
}

#[test]
fn clone_copies_prototype_nodes_into_target() {
    let base = spawn_server();
    let client = Client::new();

    // Source graph with one non-omega node, marked a prototype.
    let source: Value = post(&client, &base, "/v1/graph/create", "a", json!({"name": "src", "description": "d"}))
        .json()
        .unwrap();
    let sid = source["id"].as_str().unwrap().to_string();
    post(&client, &base, "/v1/node/add", "a", json!({"graph": sid, "name": "task-1", "content": {"task": 1}}));
    let resp = post(&client, &base, "/v1/graph/prototype", "a", json!({"id": sid}));
    assert_eq!(resp.status(), StatusCode::OK);

    // Target graph starts with just its omega.
    let target: Value = post(&client, &base, "/v1/graph/create", "a", json!({"name": "dst", "description": "d"}))
        .json()
        .unwrap();
    let tid = target["id"].as_str().unwrap().to_string();
    let omega = target["omega"].as_str().unwrap().to_string();

    // Clone the prototype into the target: 200 with a mapping of length 1.
    let resp = post(&client, &base, "/v1/graph/clone", "a", json!({"source": sid, "target": tid}));
    assert_eq!(resp.status(), StatusCode::OK);
    let mapping: Value = resp.json().unwrap();
    let mapping = mapping.as_object().expect("mapping should be a JSON object");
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

    let source: Value = post(&client, &base, "/v1/graph/create", "a", json!({"name": "src", "description": "d"}))
        .json()
        .unwrap();
    let sid = source["id"].as_str().unwrap().to_string();
    let target: Value = post(&client, &base, "/v1/graph/create", "a", json!({"name": "dst", "description": "d"}))
        .json()
        .unwrap();
    let tid = target["id"].as_str().unwrap().to_string();

    // Source is not a prototype: clone is rejected.
    let resp = post(&client, &base, "/v1/graph/clone", "a", json!({"source": sid, "target": tid}));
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

    let graph: Value = post(&client, &base, "/v1/graph/create", "a", json!({"name": "g1", "description": "d"}))
        .json()
        .unwrap();
    let gid = graph["id"].as_str().unwrap().to_string();
    post(&client, &base, "/v1/graph/create", "a", json!({"name": "g2", "description": "d"}));

    // Without the filter, both graphs come back.
    let all: Vec<Value> = client.get(format!("{base}/v1/graphs")).send().unwrap().json().unwrap();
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
    let resp = post(&client, &base, "/v1/graph/prototype", "a", json!({"id": gid}));
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = resp.json().unwrap();
    assert_eq!(body["ok"], true);

    let protos: Vec<Value> = client
        .get(format!("{base}/v1/graphs?prototype=true"))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(protos.len(), 1, "prototype filter should return the marked graph");
    assert_eq!(protos[0]["id"], gid);

    // Unmarking removes it from the filter again.
    let resp = post(&client, &base, "/v1/graph/unprototype", "a", json!({"id": gid}));
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = resp.json().unwrap();
    assert_eq!(body["ok"], true);

    let protos: Vec<Value> = client
        .get(format!("{base}/v1/graphs?prototype=true"))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(protos.len(), 0, "unmarked graph should drop out of the prototype filter");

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

    let graph: Value = post(&client, &base, "/v1/graph/create", "a", json!({"name": "g", "description": "d"}))
        .json()
        .unwrap();
    let gid = graph["id"].as_str().unwrap().to_string();
    let omega = graph["omega"].as_str().unwrap().to_string();

    // One node depending on omega is the ready frontier while open.
    let node: Value = post(&client, &base, "/v1/node/add", "a", json!({"graph": gid, "name": "task-1", "content": {"task": 1}}))
        .json()
        .unwrap();
    let nid = node["id"].as_str().unwrap().to_string();
    let resp = post(&client, &base, "/v1/edge/add", "a", json!({"graph": gid, "from": nid, "to": omega}));
    assert_eq!(resp.status(), StatusCode::OK);

    // First claim-next: 200 with the claimed node.
    let resp = post(&client, &base, "/v1/node/claim-next", "a", json!({"graph": gid}));
    assert_eq!(resp.status(), StatusCode::OK);
    let claimed: Value = resp.json().unwrap();
    assert_eq!(claimed["id"], nid);
    assert_eq!(claimed["status"], "claimed");

    // Nothing else is ready (omega waits on the still-open node): 204, empty body.
    let resp = post(&client, &base, "/v1/node/claim-next", "a", json!({"graph": gid}));
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);
    assert!(resp.text().unwrap().is_empty(), "204 should have an empty body");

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
    let graph: Value = post(&client, &base, "/v1/graph/create", "a", json!({"name": "g", "description": "d"}))
        .json()
        .unwrap();
    let gid = graph["id"].as_str().unwrap().to_string();
    let omega = graph["omega"].as_str().unwrap().to_string();

    let node: Value = post(&client, &base, "/v1/node/add", "a", json!({"graph": gid, "name": "task-1", "content": {}}))
        .json()
        .unwrap();
    let nid = node["id"].as_str().unwrap().to_string();
    let resp = post(&client, &base, "/v1/edge/add", "a", json!({"graph": gid, "from": nid, "to": omega}));
    assert_eq!(resp.status(), StatusCode::OK);

    // Claim the one ready node; now nothing is ready (omega gated by the open node).
    let resp = post(&client, &base, "/v1/node/claim-next", "a", json!({"graph": gid}));
    assert_eq!(resp.status(), StatusCode::OK);

    // A bounded wait with nothing ready returns 204 after roughly the wait.
    let start = std::time::Instant::now();
    let resp = post(&client, &base, "/v1/node/claim-next?wait=0.3", "a", json!({"graph": gid}));
    let elapsed = start.elapsed();
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);
    assert!(resp.text().unwrap().is_empty(), "204 should have an empty body");
    assert!(elapsed >= std::time::Duration::from_millis(250), "should have waited ~0.3s, waited {elapsed:?}");
    assert!(elapsed < std::time::Duration::from_secs(2), "should not overshoot the wait, waited {elapsed:?}");
}

#[test]
fn claim_next_wait_wakes_on_mutation() {
    let base = spawn_server();
    let client = Client::new();

    // Two nodes: `b` gates `a` (a→b), and `b` gates omega (b→omega). While both
    // are open, `a` is the only ready node. Claim it away so nothing is ready,
    // then close it from a background thread to make `b` ready.
    let graph: Value = post(&client, &base, "/v1/graph/create", "a", json!({"name": "g", "description": "d"}))
        .json()
        .unwrap();
    let gid = graph["id"].as_str().unwrap().to_string();
    let omega = graph["omega"].as_str().unwrap().to_string();

    let a: Value = post(&client, &base, "/v1/node/add", "a", json!({"graph": gid, "name": "a", "content": {}}))
        .json()
        .unwrap();
    let b: Value = post(&client, &base, "/v1/node/add", "a", json!({"graph": gid, "name": "b", "content": {}}))
        .json()
        .unwrap();
    let aid = a["id"].as_str().unwrap().to_string();
    let bid = b["id"].as_str().unwrap().to_string();

    // a depends on b, b depends on omega: a is the sole ready node while open.
    post(&client, &base, "/v1/edge/add", "a", json!({"graph": gid, "from": aid, "to": bid}));
    post(&client, &base, "/v1/edge/add", "a", json!({"graph": gid, "from": bid, "to": omega}));

    // Claim a. Now nothing is ready until a closes and b becomes the frontier.
    let claimed: Value = post(&client, &base, "/v1/node/claim-next", "a", json!({"graph": gid}))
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
        post(&client, &bg_base, "/v1/node/close", "a", json!({"node": bg_aid, "resolution": "done"}));
        let _ = bg_gid; // graph id captured for clarity
    });

    // Long-poll with a generous wait; the mutation should wake us well before it.
    let start = std::time::Instant::now();
    let resp = post(&client, &base, "/v1/node/claim-next?wait=5", "a", json!({"graph": gid}));
    let elapsed = start.elapsed();
    assert_eq!(resp.status(), StatusCode::OK);
    let claimed: Value = resp.json().unwrap();
    assert_eq!(claimed["id"], bid, "the newly-ready node b should be claimed");
    assert_eq!(claimed["status"], "claimed");
    assert!(elapsed < std::time::Duration::from_secs(3), "wake should be well before the 5s deadline, took {elapsed:?}");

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

    let gid = body["graph"]["id"].as_str().expect("graph id present").to_string();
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
    assert!(nodes.iter().any(|n| n["name"] == "a"), "node a present by name");
    assert!(nodes.iter().any(|n| n["name"] == "b"), "node b present by name");
}

#[test]
fn heartbeat_extends_a_claimed_node() {
    let base = spawn_server();
    let client = Client::new();

    let graph: Value = post(&client, &base, "/v1/graph/create", "a", json!({"name": "g", "description": "d"}))
        .json()
        .unwrap();
    let gid = graph["id"].as_str().unwrap().to_string();
    let node: Value = post(&client, &base, "/v1/node/add", "a", json!({"graph": gid, "name": "n", "content": {}}))
        .json()
        .unwrap();
    let nid = node["id"].as_str().unwrap().to_string();

    // A heartbeat on a claimed node succeeds.
    let resp = post(&client, &base, "/v1/node/claim", "a", json!({"node": nid}));
    assert_eq!(resp.status(), StatusCode::OK);
    let resp = post(&client, &base, "/v1/node/heartbeat", "a", json!({"node": nid}));
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = resp.json().unwrap();
    assert_eq!(body["ok"], true);

    // A heartbeat on a node that is not claimed conflicts.
    let other: Value = post(&client, &base, "/v1/node/add", "a", json!({"graph": gid, "name": "m", "content": {}}))
        .json()
        .unwrap();
    let oid = other["id"].as_str().unwrap().to_string();
    let resp = post(&client, &base, "/v1/node/heartbeat", "a", json!({"node": oid}));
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

    let graph: Value = post(&client, &base, "/v1/graph/create", "a", json!({"name": "g", "description": "d"}))
        .json()
        .unwrap();
    let gid = graph["id"].as_str().unwrap().to_string();

    let resp = post(&client, &base, "/v1/graph/reclaim-stale", "a", json!({"graph": gid}));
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

    let graph: Value = post(&client, &base, "/v1/graph/create", "a", json!({"name": "g", "description": "d"}))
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
    assert!(ct.starts_with("text/event-stream"), "unexpected content-type {ct}");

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
    assert!(snapshot["ready"].is_array(), "snapshot carries a ready array");
    assert!(snapshot["status"]["status"].is_string(), "snapshot carries the graph status");
}

#[test]
fn add_note_returns_entry_and_reads_filter_by_topic() {
    let base = spawn_server();
    let client = Client::new();

    let graph: Value = post(&client, &base, "/v1/graph/create", "a", json!({"name": "g", "description": "d"}))
        .json()
        .unwrap();
    let gid = graph["id"].as_str().unwrap().to_string();

    let node: Value = post(&client, &base, "/v1/node/add", "a", json!({"graph": gid, "name": "task-1", "content": {"task": 1}}))
        .json()
        .unwrap();
    let nid = node["id"].as_str().unwrap().to_string();

    // Add a note: the response is the appended log entry.
    let resp = post(&client, &base, "/v1/node/add-note", "opr", json!({"node": nid, "topic": "deviation", "data": {"why": "slow"}}));
    assert_eq!(resp.status(), StatusCode::OK);
    let entry: Value = resp.json().unwrap();
    assert_eq!(entry["actor"], "opr");
    assert_eq!(entry["kind"], "note");
    assert_eq!(entry["topic"], "deviation");
    assert_eq!(entry["data"]["why"], "slow");

    // A second note under a different topic.
    let resp = post(&client, &base, "/v1/node/add-note", "opr", json!({"node": nid, "topic": "review", "data": {"ok": true}}));
    assert_eq!(resp.status(), StatusCode::OK);

    // Node notes, unfiltered: both notes.
    let notes: Vec<Value> = client.get(format!("{base}/v1/node/{nid}/notes")).send().unwrap().json().unwrap();
    assert_eq!(notes.len(), 2);

    // Filter to a matching topic: one note.
    let notes: Vec<Value> = client.get(format!("{base}/v1/node/{nid}/notes?topic=deviation")).send().unwrap().json().unwrap();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0]["topic"], "deviation");

    // A non-matching topic: empty.
    let notes: Vec<Value> = client.get(format!("{base}/v1/node/{nid}/notes?topic=nope")).send().unwrap().json().unwrap();
    assert!(notes.is_empty());

    // An empty topic query means no filter: both notes.
    let notes: Vec<Value> = client.get(format!("{base}/v1/node/{nid}/notes?topic=")).send().unwrap().json().unwrap();
    assert_eq!(notes.len(), 2);
}

#[test]
fn graph_note_add_and_read_are_owner_local() {
    let base = spawn_server();
    let client = Client::new();

    let graph: Value = post(&client, &base, "/v1/graph/create", "a", json!({"name": "g", "description": "d"}))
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

    let graph: Value = post(&client, &base, "/v1/graph/create", "a", json!({"name": "g", "description": "d"}))
        .json()
        .unwrap();
    let gid = graph["id"].as_str().unwrap().to_string();

    let node: Value = post(&client, &base, "/v1/node/add", "a", json!({"graph": gid, "name": "task-1", "content": {}}))
        .json()
        .unwrap();
    let nid = node["id"].as_str().unwrap().to_string();

    post(&client, &base, "/v1/node/add-note", "opr", json!({"node": nid, "topic": "t", "data": {"n": 1}}));

    let groups: Vec<Value> = client.get(format!("{base}/v1/graph/{gid}/node-notes")).send().unwrap().json().unwrap();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0]["node"], nid);
    assert_eq!(groups[0]["name"], "task-1");
    let notes = groups[0]["notes"].as_array().unwrap();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0]["topic"], "t");

    // A non-matching topic filter drops the group.
    let groups: Vec<Value> = client.get(format!("{base}/v1/graph/{gid}/node-notes?topic=nope")).send().unwrap().json().unwrap();
    assert!(groups.is_empty());
}

#[test]
fn graph_add_note_rejects_sealed_graph_and_invalid_topic() {
    let base = spawn_server();
    let client = Client::new();
    let graph: Value = post(&client, &base, "/v1/graph/create", "a", json!({"name": "g", "description": "d"}))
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

    let graph: Value = post(&client, &base, "/v1/graph/create", "a", json!({"name": "g", "description": "d"}))
        .json()
        .unwrap();
    let gid = graph["id"].as_str().unwrap().to_string();

    let node: Value = post(&client, &base, "/v1/node/add", "a", json!({"graph": gid, "name": "task-1", "content": {}}))
        .json()
        .unwrap();
    let nid = node["id"].as_str().unwrap().to_string();

    let resp = post(&client, &base, "/v1/graph/seal", "a", json!({"id": gid}));
    assert_eq!(resp.status(), StatusCode::OK);

    let resp = post(&client, &base, "/v1/node/add-note", "opr", json!({"node": nid, "topic": "t", "data": {}}));
    assert_error(resp, StatusCode::CONFLICT, "sealed");
}

#[test]
fn add_note_with_empty_topic_is_bad_request() {
    let base = spawn_server();
    let client = Client::new();

    let graph: Value = post(&client, &base, "/v1/graph/create", "a", json!({"name": "g", "description": "d"}))
        .json()
        .unwrap();
    let gid = graph["id"].as_str().unwrap().to_string();

    let node: Value = post(&client, &base, "/v1/node/add", "a", json!({"graph": gid, "name": "task-1", "content": {}}))
        .json()
        .unwrap();
    let nid = node["id"].as_str().unwrap().to_string();

    let resp = post(&client, &base, "/v1/node/add-note", "opr", json!({"node": nid, "topic": "", "data": {}}));
    assert_error(resp, StatusCode::BAD_REQUEST, "invalid_topic");
}
