//! Codex App Server provider driver.

use std::collections::HashMap;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cog_core::{AgentAddress, Provider};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{RwLock, broadcast, mpsc, oneshot};

use crate::broker::{DriverError, DriverFuture, ProviderDriver};

pub struct CodexDriver {
    command: Vec<String>,
    endpoint: Option<String>,
    completion_timeout: Duration,
    runtimes: tokio::sync::Mutex<HashMap<String, Arc<CodexConnection>>>,
}

impl CodexDriver {
    pub fn new(command: Vec<String>, endpoint: Option<String>, completion_timeout_ms: u64) -> Self {
        Self {
            command,
            endpoint,
            completion_timeout: Duration::from_millis(completion_timeout_ms),
            runtimes: tokio::sync::Mutex::new(HashMap::new()),
        }
    }

    async fn connection(
        &self,
        address: &AgentAddress,
    ) -> Result<Arc<CodexConnection>, DriverError> {
        let mut runtimes = self.runtimes.lock().await;
        if let Some(connection) = runtimes.get(address.id.as_str()) {
            if !connection.dead.load(Ordering::SeqCst) {
                return Ok(connection.clone());
            }
            runtimes.remove(address.id.as_str());
        }
        let connection =
            CodexConnection::spawn(address, &self.command, self.endpoint.as_deref()).await?;
        runtimes.insert(address.id.as_str().to_owned(), connection.clone());
        Ok(connection)
    }
}

impl ProviderDriver for CodexDriver {
    fn provider(&self) -> Provider {
        Provider::Codex
    }

    fn ensure<'a>(&'a self, address: &'a AgentAddress) -> DriverFuture<'a> {
        Box::pin(async move { self.connection(address).await.map(|_| ()) })
    }

    fn deliver<'a>(&'a self, address: &'a AgentAddress, input: &'a str) -> DriverFuture<'a> {
        Box::pin(async move {
            let connection = self.connection(address).await?;
            let mut completions = connection.completions.subscribe();
            if let Some(turn_id) = connection.active_turn.read().await.clone() {
                let (method, params) = delivery_request(address, input, Some(&turn_id));
                let steered = connection.rpc(method, params).await;
                match steered {
                    Ok(_) => {
                        return wait_for_turn_completion(
                            &mut completions,
                            &turn_id,
                            self.completion_timeout,
                        )
                        .await;
                    }
                    Err(RpcFailure::Transient(message)) => {
                        return Err(DriverError::Transient(message));
                    }
                    Err(RpcFailure::Closed(message)) => {
                        return Err(DriverError::MissingRuntime(message));
                    }
                    Err(RpcFailure::Response(_)) => {
                        *connection.active_turn.write().await = None;
                    }
                }
            }
            let (method, params) = delivery_request(address, input, None);
            let result = connection
                .rpc(method, params)
                .await
                .map_err(map_delivery_rpc)?;
            let turn_id = result
                .pointer("/turn/id")
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    DriverError::Permanent("Codex turn/start returned no turn id".into())
                })?;
            *connection.active_turn.write().await = Some(turn_id.to_owned());
            wait_for_turn_completion(&mut completions, turn_id, self.completion_timeout).await
        })
    }

    fn retire<'a>(&'a self, address: &'a AgentAddress) -> DriverFuture<'a> {
        Box::pin(async move {
            if let Some(connection) = self.runtimes.lock().await.remove(address.id.as_str()) {
                connection.dead.store(true, Ordering::SeqCst);
                let _ = connection.child.lock().await.kill().await;
            }
            Ok(())
        })
    }
}

fn delivery_request(
    address: &AgentAddress,
    input: &str,
    active_turn: Option<&str>,
) -> (&'static str, Value) {
    match active_turn {
        Some(turn_id) => (
            "turn/steer",
            json!({
                "threadId": address.session,
                "input": [{"type":"text","text":input}],
                "expectedTurnId": turn_id,
            }),
        ),
        None => (
            "turn/start",
            json!({
                "threadId": address.session,
                "input": [{"type":"text","text":input}],
                "cwd": address.cwd,
            }),
        ),
    }
}

fn map_delivery_rpc(error: RpcFailure) -> DriverError {
    match error {
        RpcFailure::Transient(message) => DriverError::Transient(message),
        RpcFailure::Closed(message) => DriverError::MissingRuntime(message),
        RpcFailure::Response(message) => DriverError::Permanent(message),
    }
}

struct CodexConnection {
    writer: mpsc::Sender<Value>,
    pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Value>>>>,
    active_turn: Arc<RwLock<Option<String>>>,
    completions: broadcast::Sender<TurnCompletion>,
    next_id: AtomicU64,
    dead: Arc<AtomicBool>,
    child: tokio::sync::Mutex<Child>,
}

impl CodexConnection {
    async fn spawn(
        address: &AgentAddress,
        command: &[String],
        endpoint: Option<&str>,
    ) -> Result<Arc<Self>, DriverError> {
        let (program, args) = command
            .split_first()
            .ok_or_else(|| DriverError::Permanent("empty Codex command".into()))?;
        if endpoint.is_some_and(|endpoint| endpoint != "stdio://") {
            return Err(DriverError::Permanent(
                "embedded Codex driver currently requires the stdio:// App Server transport".into(),
            ));
        }
        let mut process = Command::new(program);
        process
            .args(args)
            .current_dir(&address.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(endpoint) = endpoint {
            process.arg("--listen").arg(endpoint);
        }
        let mut child = process.spawn().map_err(spawn_error)?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| DriverError::Transient("Codex stdin unavailable".into()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| DriverError::Transient("Codex stdout unavailable".into()))?;
        if let Some(stderr) = child.stderr.take() {
            tokio::spawn(async move {
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    eprintln!("codex app-server: {line}");
                }
            });
        }

        let pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Value>>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let active_turn = Arc::new(RwLock::new(None));
        let (completions, _) = broadcast::channel(64);
        let dead = Arc::new(AtomicBool::new(false));
        let (writer, mut writes) = mpsc::channel::<Value>(64);
        let writer_dead = dead.clone();
        tokio::spawn(async move {
            let mut stdin = stdin;
            while let Some(message) = writes.recv().await {
                let mut encoded = message.to_string();
                encoded.push('\n');
                if stdin.write_all(encoded.as_bytes()).await.is_err()
                    || stdin.flush().await.is_err()
                {
                    writer_dead.store(true, Ordering::SeqCst);
                    break;
                }
            }
        });

        let read_pending = pending.clone();
        let read_active = active_turn.clone();
        let read_completions = completions.clone();
        let read_dead = dead.clone();
        let read_writer = writer.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let Ok(message) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                if let Some(method) = message.get("method").and_then(Value::as_str) {
                    if let Some(id) = message.get("id").cloned() {
                        let _ = read_writer
                            .send(json!({"id":id,"error":{"code":-32601,
                                "message":"cogd broker cannot answer interactive provider requests"}}))
                            .await;
                        continue;
                    }
                    update_active_turn(&read_active, &read_completions, method, &message).await;
                    continue;
                }
                if let Some(id) = message.get("id").and_then(Value::as_u64)
                    && let Some(sender) = read_pending.lock().unwrap().remove(&id)
                {
                    let _ = sender.send(message);
                }
            }
            read_dead.store(true, Ordering::SeqCst);
            read_pending.lock().unwrap().clear();
        });

        let connection = Arc::new(Self {
            writer,
            pending,
            active_turn,
            completions,
            next_id: AtomicU64::new(1),
            dead,
            child: tokio::sync::Mutex::new(child),
        });
        connection
            .rpc(
                "initialize",
                json!({"clientInfo":{"name":"cogd","title":"Cog Agent Mail Broker",
                    "version":env!("CARGO_PKG_VERSION")}}),
            )
            .await
            .map_err(map_delivery_rpc)?;
        connection
            .writer
            .send(json!({"method":"initialized","params":{}}))
            .await
            .map_err(|_| {
                DriverError::Transient("Codex App Server closed during initialize".into())
            })?;
        connection
            .rpc("thread/resume", json!({"threadId":address.session}))
            .await
            .map_err(|error| match error {
                RpcFailure::Response(message) => DriverError::Permanent(message),
                other => map_delivery_rpc(other),
            })?;
        Ok(connection)
    }

    async fn rpc(&self, method: &str, params: Value) -> Result<Value, RpcFailure> {
        if self.dead.load(Ordering::SeqCst) {
            return Err(RpcFailure::Closed(
                "Codex App Server connection is closed".into(),
            ));
        }
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (send, receive) = oneshot::channel();
        self.pending.lock().unwrap().insert(id, send);
        if self
            .writer
            .send(json!({"method":method,"id":id,"params":params}))
            .await
            .is_err()
        {
            self.pending.lock().unwrap().remove(&id);
            return Err(RpcFailure::Closed(
                "Codex App Server writer is closed".into(),
            ));
        }
        let response = match tokio::time::timeout(std::time::Duration::from_secs(30), receive).await
        {
            Ok(Ok(response)) => response,
            Ok(Err(_)) => {
                self.pending.lock().unwrap().remove(&id);
                return Err(RpcFailure::Closed(format!(
                    "Codex {method} connection closed"
                )));
            }
            Err(_) => {
                self.pending.lock().unwrap().remove(&id);
                return Err(RpcFailure::Transient(format!("Codex {method} timed out")));
            }
        };
        if let Some(error) = response.get("error") {
            let code = error
                .get("code")
                .and_then(Value::as_i64)
                .unwrap_or_default();
            let message = error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("unknown App Server error")
                .to_owned();
            return if code == -32001 {
                Err(RpcFailure::Transient(message))
            } else {
                Err(RpcFailure::Response(message))
            };
        }
        Ok(response.get("result").cloned().unwrap_or(Value::Null))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TurnCompletion {
    id: String,
    status: String,
    error: Option<String>,
}

async fn wait_for_turn_completion(
    completions: &mut broadcast::Receiver<TurnCompletion>,
    expected_turn_id: &str,
    timeout: Duration,
) -> Result<(), DriverError> {
    let wait = async {
        loop {
            match completions.recv().await {
                Ok(completion) if completion.id == expected_turn_id => {
                    return if completion.status == "completed" {
                        Ok(())
                    } else {
                        Err(DriverError::Transient(format!(
                            "Codex turn {} finished with status {}{}",
                            completion.id,
                            completion.status,
                            completion
                                .error
                                .as_deref()
                                .map(|error| format!(": {error}"))
                                .unwrap_or_default()
                        )))
                    };
                }
                Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => {
                    return Err(DriverError::MissingRuntime(
                        "Codex App Server closed before turn completion".into(),
                    ));
                }
            }
        }
    };
    tokio::time::timeout(timeout, wait).await.map_err(|_| {
        DriverError::Transient(format!(
            "Codex turn {expected_turn_id} completion timed out"
        ))
    })?
}

#[derive(Debug)]
enum RpcFailure {
    Transient(String),
    Closed(String),
    Response(String),
}

fn spawn_error(error: std::io::Error) -> DriverError {
    if error.kind() == std::io::ErrorKind::NotFound {
        DriverError::MissingRuntime(error.to_string())
    } else {
        DriverError::Transient(error.to_string())
    }
}

async fn update_active_turn(
    active: &RwLock<Option<String>>,
    completions: &broadcast::Sender<TurnCompletion>,
    method: &str,
    message: &Value,
) {
    match method {
        "turn/started" => {
            if let Some(id) = message.pointer("/params/turn/id").and_then(Value::as_str) {
                *active.write().await = Some(id.to_owned());
            }
        }
        "turn/completed" => {
            let Some(id) = message.pointer("/params/turn/id").and_then(Value::as_str) else {
                return;
            };
            let status = message
                .pointer("/params/turn/status")
                .and_then(Value::as_str)
                .unwrap_or("failed");
            let error = message
                .pointer("/params/turn/error/message")
                .and_then(Value::as_str)
                .map(str::to_owned);
            let mut current = active.write().await;
            if current.as_deref() == Some(id) {
                *current = None;
            }
            let _ = completions.send(TurnCompletion {
                id: id.to_owned(),
                status: status.to_owned(),
                error,
            });
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn turn_notifications_track_active_turn() {
        let active = RwLock::new(None);
        let (completions, _) = broadcast::channel(4);
        update_active_turn(
            &active,
            &completions,
            "turn/started",
            &json!({"params":{"turn":{"id":"turn-1"}}}),
        )
        .await;
        assert_eq!(active.read().await.as_deref(), Some("turn-1"));
        let mut receiver = completions.subscribe();
        update_active_turn(
            &active,
            &completions,
            "turn/completed",
            &json!({"params":{"turn":{"id":"turn-1","status":"completed"}}}),
        )
        .await;
        assert!(active.read().await.is_none());
        assert_eq!(receiver.recv().await.unwrap().status, "completed");
    }

    #[tokio::test]
    async fn only_matching_successful_completion_accepts_delivery() {
        let (send, mut receive) = broadcast::channel(4);
        send.send(TurnCompletion {
            id: "other".into(),
            status: "completed".into(),
            error: None,
        })
        .unwrap();
        send.send(TurnCompletion {
            id: "expected".into(),
            status: "interrupted".into(),
            error: Some("stopped".into()),
        })
        .unwrap();
        let error = wait_for_turn_completion(&mut receive, "expected", Duration::from_millis(100))
            .await
            .unwrap_err();
        assert!(matches!(error, DriverError::Transient(_)));
    }

    #[test]
    fn active_turn_steers_and_idle_thread_starts() {
        let address = AgentAddress {
            id: cog_core::HashId::from_stored("a"),
            name: "agent".into(),
            provider: Provider::Codex,
            session: "thread-1".into(),
            cwd: "/repo".into(),
            created_at: 0,
            retired_at: None,
            retired_reason: None,
        };
        let (method, params) = delivery_request(&address, "mail", Some("turn-1"));
        assert_eq!(method, "turn/steer");
        assert_eq!(params["expectedTurnId"], "turn-1");
        let (method, params) = delivery_request(&address, "mail", None);
        assert_eq!(method, "turn/start");
        assert_eq!(params["cwd"], "/repo");
    }
}
