//! Claude resumable streaming CLI provider driver.

use std::collections::HashMap;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use cog_core::{AgentAddress, Provider};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::broadcast;

use crate::broker::{DriverError, DriverFuture, ProviderDriver};

pub struct ClaudeDriver {
    command: Vec<String>,
    completion_timeout: Duration,
    runtimes: tokio::sync::Mutex<HashMap<String, Arc<ClaudeRuntime>>>,
}

impl ClaudeDriver {
    pub fn new(command: Vec<String>, completion_timeout_ms: u64) -> Self {
        Self {
            command,
            completion_timeout: Duration::from_millis(completion_timeout_ms),
            runtimes: tokio::sync::Mutex::new(HashMap::new()),
        }
    }

    async fn runtime(&self, address: &AgentAddress) -> Result<Arc<ClaudeRuntime>, DriverError> {
        let mut runtimes = self.runtimes.lock().await;
        if let Some(runtime) = runtimes.get(address.id.as_str()) {
            if !runtime.dead.load(Ordering::SeqCst) {
                return Ok(runtime.clone());
            }
            runtimes.remove(address.id.as_str());
        }
        let runtime = ClaudeRuntime::spawn(address, &self.command).await?;
        runtimes.insert(address.id.as_str().to_owned(), runtime.clone());
        Ok(runtime)
    }
}

impl ProviderDriver for ClaudeDriver {
    fn provider(&self) -> Provider {
        Provider::Claude
    }

    fn ensure<'a>(&'a self, address: &'a AgentAddress) -> DriverFuture<'a> {
        Box::pin(async move { self.runtime(address).await.map(|_| ()) })
    }

    fn deliver<'a>(&'a self, address: &'a AgentAddress, input: &'a str) -> DriverFuture<'a> {
        Box::pin(async move {
            let runtime = self.runtime(address).await?;
            if runtime.dead.load(Ordering::SeqCst) {
                return Err(DriverError::MissingRuntime(
                    "Claude streaming process exited".into(),
                ));
            }
            let mut completions = runtime.completions.subscribe();
            let mut encoded = user_frame(input).to_string();
            encoded.push('\n');
            let mut stdin = runtime.stdin.lock().await;
            if let Err(error) = stdin.write_all(encoded.as_bytes()).await {
                runtime.dead.store(true, Ordering::SeqCst);
                return Err(DriverError::Transient(error.to_string()));
            }
            if let Err(error) = stdin.flush().await {
                runtime.dead.store(true, Ordering::SeqCst);
                return Err(DriverError::Transient(error.to_string()));
            }
            wait_for_result(&mut completions, self.completion_timeout).await
        })
    }

    fn retire<'a>(&'a self, address: &'a AgentAddress) -> DriverFuture<'a> {
        Box::pin(async move {
            if let Some(runtime) = self.runtimes.lock().await.remove(address.id.as_str()) {
                runtime.dead.store(true, Ordering::SeqCst);
                let _ = runtime.child.lock().await.kill().await;
            }
            Ok(())
        })
    }
}

struct ClaudeRuntime {
    stdin: tokio::sync::Mutex<tokio::process::ChildStdin>,
    child: tokio::sync::Mutex<Child>,
    dead: Arc<AtomicBool>,
    completions: broadcast::Sender<ClaudeCompletion>,
}

impl ClaudeRuntime {
    async fn spawn(address: &AgentAddress, command: &[String]) -> Result<Arc<Self>, DriverError> {
        let (program, args) = command
            .split_first()
            .ok_or_else(|| DriverError::Permanent("empty Claude command".into()))?;
        let mut process = Command::new(program);
        process
            .args(args)
            .arg("-p")
            .arg("--resume")
            .arg(&address.session)
            .arg("--input-format")
            .arg("stream-json")
            .arg("--output-format")
            .arg("stream-json")
            .arg("--verbose")
            .current_dir(&address.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = process.spawn().map_err(spawn_error)?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| DriverError::Transient("Claude stdin unavailable".into()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| DriverError::Transient("Claude stdout unavailable".into()))?;
        let dead = Arc::new(AtomicBool::new(false));
        let (completions, _) = broadcast::channel(64);
        let stdout_dead = dead.clone();
        let stdout_completions = completions.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if let Ok(event) = serde_json::from_str::<Value>(&line)
                    && event.get("type").and_then(Value::as_str) == Some("result")
                {
                    let completion = claude_completion(&event);
                    if !completion.success {
                        eprintln!("claude streaming session result: {event}");
                    }
                    let _ = stdout_completions.send(completion);
                }
            }
            stdout_dead.store(true, Ordering::SeqCst);
        });
        if let Some(stderr) = child.stderr.take() {
            tokio::spawn(async move {
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    eprintln!("claude: {line}");
                }
            });
        }
        Ok(Arc::new(Self {
            stdin: tokio::sync::Mutex::new(stdin),
            child: tokio::sync::Mutex::new(child),
            dead,
            completions,
        }))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ClaudeCompletion {
    success: bool,
    detail: String,
}

fn claude_completion(event: &Value) -> ClaudeCompletion {
    let subtype = event
        .get("subtype")
        .and_then(Value::as_str)
        .unwrap_or("unknown");
    let detail = event
        .get("error")
        .or_else(|| event.get("result"))
        .and_then(Value::as_str)
        .unwrap_or(subtype)
        .to_owned();
    ClaudeCompletion {
        success: subtype == "success"
            && event.get("is_error").and_then(Value::as_bool) != Some(true),
        detail,
    }
}

async fn wait_for_result(
    completions: &mut broadcast::Receiver<ClaudeCompletion>,
    timeout: Duration,
) -> Result<(), DriverError> {
    let wait = async {
        loop {
            match completions.recv().await {
                Ok(completion) if completion.success => return Ok(()),
                Ok(completion) => {
                    return Err(DriverError::Transient(format!(
                        "Claude turn did not complete successfully: {}",
                        completion.detail
                    )));
                }
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => {
                    return Err(DriverError::MissingRuntime(
                        "Claude streaming process closed before a result".into(),
                    ));
                }
            }
        }
    };
    tokio::time::timeout(timeout, wait)
        .await
        .map_err(|_| DriverError::Transient("Claude result timed out".into()))?
}

fn user_frame(input: &str) -> Value {
    json!({
        "type":"user",
        "message":{"role":"user","content":input},
        "parent_tool_use_id":Value::Null,
    })
}

fn spawn_error(error: std::io::Error) -> DriverError {
    if error.kind() == std::io::ErrorKind::NotFound {
        DriverError::MissingRuntime(error.to_string())
    } else {
        DriverError::Transient(error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_frame_matches_streaming_user_message_shape() {
        assert_eq!(
            user_frame("mail"),
            json!({"type":"user","message":{"role":"user","content":"mail"},
                "parent_tool_use_id":null})
        );
    }

    #[tokio::test]
    async fn delivery_waits_for_a_success_result() {
        let (send, mut receive) = broadcast::channel(2);
        send.send(claude_completion(
            &json!({"type":"result","subtype":"success","is_error":false}),
        ))
        .unwrap();
        wait_for_result(&mut receive, Duration::from_millis(100))
            .await
            .unwrap();

        let (send, mut receive) = broadcast::channel(2);
        send.send(claude_completion(
            &json!({"type":"result","subtype":"error_during_execution","is_error":true,
                "error":"tool failed"}),
        ))
        .unwrap();
        assert!(matches!(
            wait_for_result(&mut receive, Duration::from_millis(100)).await,
            Err(DriverError::Transient(_))
        ));
    }
}
