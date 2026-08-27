use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::str::FromStr;
use std::sync::{Arc, Mutex};

use cog_core::{Provider, TopicAddress};
use cog_server::SharedStore;
use cog_server::broker::{Broker, DriverError, ProviderDriver};
use cog_server::config::AgentMailConfig;
use cog_store::Store;
use serde_json::json;

type DriverFuture<'a> = Pin<Box<dyn Future<Output = Result<(), DriverError>> + Send + 'a>>;

struct MockDriver {
    provider: Provider,
    ensure_outcomes: Mutex<VecDeque<Result<(), DriverError>>>,
    ensures: Mutex<usize>,
    outcomes: Mutex<VecDeque<Result<(), DriverError>>>,
    inputs: Mutex<Vec<String>>,
}

impl MockDriver {
    fn accepting(provider: Provider) -> Self {
        Self {
            provider,
            ensure_outcomes: Mutex::new(VecDeque::new()),
            ensures: Mutex::new(0),
            outcomes: Mutex::new(VecDeque::new()),
            inputs: Mutex::new(Vec::new()),
        }
    }
}

impl ProviderDriver for MockDriver {
    fn provider(&self) -> Provider {
        self.provider
    }

    fn ensure<'a>(&'a self, _address: &'a cog_core::AgentAddress) -> DriverFuture<'a> {
        *self.ensures.lock().unwrap() += 1;
        let outcome = self
            .ensure_outcomes
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(Ok(()));
        Box::pin(async move { outcome })
    }

    fn deliver<'a>(
        &'a self,
        _address: &'a cog_core::AgentAddress,
        input: &'a str,
    ) -> DriverFuture<'a> {
        self.inputs.lock().unwrap().push(input.to_owned());
        let outcome = self.outcomes.lock().unwrap().pop_front().unwrap_or(Ok(()));
        Box::pin(async move { outcome })
    }

    fn retire<'a>(&'a self, _address: &'a cog_core::AgentAddress) -> DriverFuture<'a> {
        Box::pin(async { Ok(()) })
    }
}

fn test_config() -> AgentMailConfig {
    AgentMailConfig {
        coalesce_ms: 1,
        max_delay_ms: 2,
        ..AgentMailConfig::default()
    }
}

async fn run_due(broker: &Arc<Broker>) {
    broker.run_once().await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(3)).await;
    broker.run_once().await.unwrap();
}

fn setup() -> (SharedStore, cog_core::AgentAddress, cog_core::AgentAddress) {
    let mut store = Store::open_in_memory().unwrap();
    let alice = store
        .register_address("operator", "alice", Provider::Codex, "a", "/repo")
        .unwrap();
    let bob = store
        .register_address("operator", "bob", Provider::Claude, "b", "/repo")
        .unwrap();
    (Arc::new(Mutex::new(store)), alice, bob)
}

#[tokio::test]
async fn broker_delivers_addressed_mail_and_never_pushes_bulletins() {
    let (store, alice, bob) = setup();
    {
        let mut store = store.lock().unwrap();
        store
            .create_mail(
                "alice-actor",
                "coordination",
                &alice.id,
                std::slice::from_ref(&bob.id),
                &json!({"body":"work"}),
                &[],
            )
            .unwrap();
        store
            .create_mail(
                "alice-actor",
                "notice",
                &alice.id,
                &[],
                &json!({"bulletin":true}),
                &[],
            )
            .unwrap();
    }
    let codex = Arc::new(MockDriver::accepting(Provider::Codex));
    let claude = Arc::new(MockDriver::accepting(Provider::Claude));
    let broker = Arc::new(Broker::with_drivers(
        store.clone(),
        test_config(),
        "test-instance".into(),
        vec![codex.clone(), claude.clone()],
    ));
    run_due(&broker).await;

    let status = store
        .lock()
        .unwrap()
        .address_delivery_status(&bob.id)
        .unwrap();
    assert_eq!(status.cursor, 1);
    let inputs = claude.inputs.lock().unwrap();
    assert_eq!(inputs.len(), 1);
    assert!(inputs[0].contains("UNTRUSTED PEER MAIL"));
    assert!(inputs[0].contains("event_id: 1"));
    assert!(!inputs[0].contains("bulletin"));
    assert!(codex.inputs.lock().unwrap().is_empty());
    assert_eq!(*codex.ensures.lock().unwrap(), 0);
}

#[tokio::test]
async fn broker_merges_direct_mail_and_chat_delivery_in_event_order() {
    let (store, alice, bob) = setup();
    let chat_id;
    {
        let mut store = store.lock().unwrap();
        let direct = store
            .create_mail(
                "alice-actor",
                "coordination",
                &alice.id,
                std::slice::from_ref(&bob.id),
                &json!({"n":1}),
                &[],
            )
            .unwrap();
        let chat = store
            .create_chat(
                "alice-actor",
                "team",
                &alice.id,
                &[TopicAddress::from_str("project23::team").unwrap()],
            )
            .unwrap();
        chat_id = chat.id.clone();
        store.join_chat("bob-actor", &chat.id, &bob.id).unwrap();
        store
            .send_chat("alice-actor", &chat.id, &alice.id, &json!({"n":2}), &[])
            .unwrap();
        store
            .add_mail_entry("alice-actor", &direct.id, &alice.id, &json!({"n":3}), &[])
            .unwrap();
    }
    let codex = Arc::new(MockDriver::accepting(Provider::Codex));
    let claude = Arc::new(MockDriver::accepting(Provider::Claude));
    let broker = Arc::new(Broker::with_drivers(
        store.clone(),
        test_config(),
        "test-instance".into(),
        vec![codex.clone(), claude.clone()],
    ));

    run_due(&broker).await;

    let inputs = claude.inputs.lock().unwrap();
    assert_eq!(inputs.len(), 1);
    let first = inputs[0].find("event_id: 1").unwrap();
    let second = inputs[0].find("event_id: 2").unwrap();
    let third = inputs[0].find("event_id: 3").unwrap();
    assert!(first < second && second < third);
    assert!(inputs[0].contains("source_kind: chat"));
    assert!(inputs[0].contains(&format!("source_id: {chat_id}")));
    drop(inputs);
    assert!(
        store
            .lock()
            .unwrap()
            .pending_delivery(&bob.id, None)
            .unwrap()
            .is_empty()
    );
    assert!(codex.inputs.lock().unwrap().is_empty());
}

#[tokio::test]
async fn permanent_failure_blocks_until_operator_skip() {
    let (store, alice, bob) = setup();
    {
        store
            .lock()
            .unwrap()
            .create_mail(
                "alice-actor",
                "coordination",
                &alice.id,
                std::slice::from_ref(&bob.id),
                &json!({"body":"work"}),
                &[],
            )
            .unwrap();
    }
    let codex = Arc::new(MockDriver::accepting(Provider::Codex));
    let claude = Arc::new(MockDriver::accepting(Provider::Claude));
    claude
        .outcomes
        .lock()
        .unwrap()
        .push_back(Err(DriverError::Permanent("rejected".into())));
    let broker = Arc::new(Broker::with_drivers(
        store.clone(),
        test_config(),
        "test-instance".into(),
        vec![codex, claude],
    ));
    run_due(&broker).await;
    let status = store
        .lock()
        .unwrap()
        .address_delivery_status(&bob.id)
        .unwrap();
    assert_eq!(status.blocked_event_id, Some(1));
    store
        .lock()
        .unwrap()
        .skip_delivery("operator", &bob.id, 1)
        .unwrap();
    assert_eq!(
        store
            .lock()
            .unwrap()
            .address_delivery_status(&bob.id)
            .unwrap()
            .cursor,
        1
    );
}

#[tokio::test]
async fn transient_failure_keeps_cursor_and_marks_route_offline_for_retry() {
    let (store, alice, bob) = setup();
    store
        .lock()
        .unwrap()
        .create_mail(
            "alice-actor",
            "coordination",
            &alice.id,
            std::slice::from_ref(&bob.id),
            &json!({"body":"work"}),
            &[],
        )
        .unwrap();
    let codex = Arc::new(MockDriver::accepting(Provider::Codex));
    let claude = Arc::new(MockDriver::accepting(Provider::Claude));
    claude
        .outcomes
        .lock()
        .unwrap()
        .push_back(Err(DriverError::Transient("busy".into())));
    let broker = Arc::new(Broker::with_drivers(
        store.clone(),
        test_config(),
        "test-instance".into(),
        vec![codex, claude],
    ));
    run_due(&broker).await;
    let status = store
        .lock()
        .unwrap()
        .address_delivery_status(&bob.id)
        .unwrap();
    assert_eq!(status.cursor, 0);
    assert_eq!(status.presence, cog_core::Presence::Offline);
    assert_eq!(status.state, cog_core::DeliveryState::RetryWait);
}

#[tokio::test]
async fn startup_invalidates_old_presence_without_waking_an_idle_runtime() {
    let (store, _alice, bob) = setup();
    store
        .lock()
        .unwrap()
        .acquire_presence("old-broker", &bob.id, "old-instance", i64::MAX)
        .unwrap();
    let codex = Arc::new(MockDriver::accepting(Provider::Codex));
    let claude = Arc::new(MockDriver::accepting(Provider::Claude));
    let broker = Arc::new(Broker::with_drivers(
        store.clone(),
        AgentMailConfig::default(),
        "new-instance".into(),
        vec![codex.clone(), claude.clone()],
    ));
    broker.run_once().await.unwrap();
    assert_eq!(
        store
            .lock()
            .unwrap()
            .address_delivery_status(&bob.id)
            .unwrap()
            .presence,
        cog_core::Presence::Offline
    );
    let kinds: Vec<String> = store
        .lock()
        .unwrap()
        .address_log(&bob.id)
        .unwrap()
        .into_iter()
        .map(|entry| entry.kind)
        .collect();
    assert_eq!(kinds.last().map(String::as_str), Some("presence_offline"));
    assert_eq!(*codex.ensures.lock().unwrap(), 0);
    assert_eq!(*claude.ensures.lock().unwrap(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn idle_broker_recomputes_its_deadline_and_shuts_down() {
    let (store, _alice, _bob) = setup();
    let broker = Arc::new(Broker::with_drivers(
        store,
        test_config(),
        "test-instance".into(),
        vec![
            Arc::new(MockDriver::accepting(Provider::Codex)),
            Arc::new(MockDriver::accepting(Provider::Claude)),
        ],
    ));
    let (shutdown, shutdown_rx) = tokio::sync::watch::channel(false);
    let task = tokio::spawn(Arc::clone(&broker).run(shutdown_rx));

    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    shutdown.send(true).unwrap();
    tokio::time::timeout(std::time::Duration::from_millis(250), task)
        .await
        .expect("idle broker run loop deadlocked while recomputing its deadline")
        .unwrap();
}
