//! Embedded single-host broker for presence and addressed Mail delivery.

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use cog_core::{AgentAddress, DeliveryState, Provider, plan_delivery};
use tokio::sync::{Notify, watch};
use tokio::task::JoinSet;

use crate::SharedStore;
use crate::config::AgentMailConfig;

pub type DriverFuture<'a> = Pin<Box<dyn Future<Output = Result<(), DriverError>> + Send + 'a>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DriverError {
    Transient(String),
    MissingRuntime(String),
    Permanent(String),
}

impl std::fmt::Display for DriverError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DriverError::Transient(message) => write!(f, "transient provider failure: {message}"),
            DriverError::MissingRuntime(message) => write!(f, "missing runtime: {message}"),
            DriverError::Permanent(message) => write!(f, "permanent provider failure: {message}"),
        }
    }
}

impl std::error::Error for DriverError {}

/// Provider-specific effects used by the broker. Durable state never lives here.
pub trait ProviderDriver: Send + Sync {
    fn provider(&self) -> Provider;
    fn ensure<'a>(&'a self, address: &'a AgentAddress) -> DriverFuture<'a>;
    fn deliver<'a>(&'a self, address: &'a AgentAddress, input: &'a str) -> DriverFuture<'a>;
    fn retire<'a>(&'a self, address: &'a AgentAddress) -> DriverFuture<'a>;
}

/// One embedded broker instance. `run_once` is deterministic apart from provider
/// effects and wall-clock scheduling, and is the boundary used by tests.
pub struct Broker {
    store: SharedStore,
    config: AgentMailConfig,
    instance: String,
    drivers: BTreeMap<String, Arc<dyn ProviderDriver>>,
    started: AtomicBool,
    wake: Arc<Notify>,
}

impl Broker {
    pub fn with_drivers(
        store: SharedStore,
        config: AgentMailConfig,
        instance: String,
        drivers: Vec<Arc<dyn ProviderDriver>>,
    ) -> Self {
        let drivers = drivers
            .into_iter()
            .map(|driver| (driver.provider().to_string(), driver))
            .collect();
        Self {
            store,
            config,
            instance,
            drivers,
            started: AtomicBool::new(false),
            wake: Arc::new(Notify::new()),
        }
    }

    pub fn new(
        store: SharedStore,
        config: AgentMailConfig,
        drivers: Vec<Arc<dyn ProviderDriver>>,
    ) -> Self {
        let instance = format!("{}-{}", std::process::id(), now_ns());
        Self::with_drivers(store, config, instance, drivers)
    }

    pub fn wake_handle(&self) -> Arc<Notify> {
        self.wake.clone()
    }

    pub async fn run_once(self: &Arc<Self>) -> Result<(), cog_store::Error> {
        if !self.started.swap(true, Ordering::SeqCst) {
            let mut store = self.lock_store();
            store.invalidate_old_presence("cogd-broker", &self.instance)?;
            store.recover_inflight_delivery_attempts("cogd-broker")?;
        }

        let addresses = self.lock_store().list_addresses()?;
        for address in addresses.iter().filter(|address| address.is_retired()) {
            if let Some(driver) = self.drivers.get(&address.provider.to_string()) {
                let _ = driver.retire(address).await;
            }
        }
        let mut deliveries = JoinSet::new();
        for address in addresses.iter().filter(|address| !address.is_retired()) {
            let broker = Arc::clone(self);
            let address = address.clone();
            deliveries.spawn(async move { broker.process_address(&address).await });
        }
        let mut first_error = None;
        while let Some(result) = deliveries.join_next().await {
            match result {
                Ok(Err(error)) if first_error.is_none() => first_error = Some(error),
                Err(error) => eprintln!("cogd broker address task failed: {error}"),
                _ => {}
            }
        }
        if let Some(error) = first_error {
            return Err(error);
        }

        if let Some(grace_ms) = self.config.offline_retire_ms {
            let cutoff = now_ns().saturating_sub(ms_to_ns(grace_ms));
            let retired = self
                .lock_store()
                .retire_offline_before("cogd-broker", cutoff)?;
            for id in retired {
                if let Some(address) = addresses.iter().find(|address| address.id == id)
                    && let Some(driver) = self.drivers.get(&address.provider.to_string())
                {
                    let _ = driver.retire(address).await;
                }
            }
        }
        Ok(())
    }

    async fn process_address(&self, address: &AgentAddress) -> Result<(), cog_store::Error> {
        let status = self.lock_store().address_delivery_status(&address.id)?;
        if matches!(
            status.state,
            DeliveryState::RetryWait | DeliveryState::Blocked | DeliveryState::InFlight
        ) {
            return Ok(());
        }
        let pending = self
            .lock_store()
            .pending_delivery(&address.id, Some(1_000))?;
        if pending.is_empty() {
            self.lock_store()
                .clear_delivery_window("cogd-broker", &address.id)?;
            return Ok(());
        }
        let observed_at = now_ns();
        let window = self.lock_store().observe_delivery_window(
            "cogd-broker",
            &address.id,
            pending.last().expect("pending is non-empty").event_id,
            observed_at,
            ms_to_ns(self.config.coalesce_ms),
            ms_to_ns(self.config.max_delay_ms),
        )?;
        if observed_at < window.deliver_after {
            return Ok(());
        }
        let plan = match plan_delivery(&pending, self.config.batch_max_bytes) {
            Ok(plan) => plan,
            Err(error) => {
                self.lock_store().block_delivery_source(
                    "cogd-broker",
                    &address.id,
                    pending[0].event_id,
                    &pending[0].cursor,
                    &error.to_string(),
                )?;
                return Ok(());
            }
        };
        let Some(driver) = self.drivers.get(&address.provider.to_string()) else {
            self.lock_store().schedule_delivery_retry(
                "cogd-broker",
                &address.id,
                now_ns().saturating_add(ms_to_ns(self.config.retry_max_ms)),
                "no provider driver",
            )?;
            return Ok(());
        };

        match driver.ensure(address).await {
            Ok(()) => {
                let lease = now_ns().saturating_add(ms_to_ns(self.config.presence_lease_ms));
                self.lock_store().acquire_presence(
                    "cogd-broker",
                    &address.id,
                    &self.instance,
                    lease,
                )?;
            }
            Err(DriverError::Permanent(message)) => {
                self.lock_store().retire_address(
                    "cogd-broker",
                    &address.id,
                    &format!("provider session unavailable: {message}"),
                )?;
                let _ = driver.retire(address).await;
                return Ok(());
            }
            Err(error @ (DriverError::Transient(_) | DriverError::MissingRuntime(_))) => {
                self.mark_offline_and_retry(address, &error.to_string())?;
                return Ok(());
            }
        }

        let attempt =
            self.lock_store()
                .begin_delivery_attempt("cogd-broker", &address.id, &plan)?;
        match self
            .deliver_with_presence(driver, address, &plan.batch.text)
            .await
        {
            Ok(()) => {
                self.lock_store().complete_delivery_attempt(
                    "cogd-broker",
                    &address.id,
                    attempt.id,
                )?;
                self.lock_store()
                    .release_presence("cogd-broker", &address.id, &self.instance)?;
            }
            Err(DriverError::Permanent(message)) => {
                self.lock_store().fail_delivery_attempt(
                    "cogd-broker",
                    &address.id,
                    attempt.id,
                    &message,
                )?;
                self.lock_store().block_delivery_source(
                    "cogd-broker",
                    &address.id,
                    pending[0].event_id,
                    &pending[0].cursor,
                    &message,
                )?;
                self.lock_store()
                    .release_presence("cogd-broker", &address.id, &self.instance)?;
            }
            Err(error @ (DriverError::Transient(_) | DriverError::MissingRuntime(_))) => {
                self.lock_store().fail_delivery_attempt(
                    "cogd-broker",
                    &address.id,
                    attempt.id,
                    &error.to_string(),
                )?;
                self.mark_offline_and_retry(address, &error.to_string())?;
            }
        }
        Ok(())
    }

    async fn deliver_with_presence(
        &self,
        driver: &Arc<dyn ProviderDriver>,
        address: &AgentAddress,
        input: &str,
    ) -> Result<(), DriverError> {
        let delivery = driver.deliver(address, input);
        tokio::pin!(delivery);
        let period = std::time::Duration::from_millis(self.config.presence_renew_ms);
        let mut renewal = tokio::time::interval_at(tokio::time::Instant::now() + period, period);
        loop {
            tokio::select! {
                result = &mut delivery => return result,
                _ = renewal.tick() => {
                    let lease = now_ns().saturating_add(ms_to_ns(self.config.presence_lease_ms));
                    self.lock_store()
                        .renew_presence(&address.id, &self.instance, lease)
                        .map_err(|error| DriverError::Transient(error.to_string()))?;
                }
            }
        }
    }

    fn mark_offline_and_retry(
        &self,
        address: &AgentAddress,
        message: &str,
    ) -> Result<(), cog_store::Error> {
        self.lock_store()
            .release_presence("cogd-broker", &address.id, &self.instance)?;
        let attempt = self
            .lock_store()
            .address_delivery_status(&address.id)?
            .retry_attempt;
        let exponent = attempt.min(20);
        let delay = self
            .config
            .retry_base_ms
            .saturating_mul(1_u64 << exponent)
            .min(self.config.retry_max_ms);
        self.lock_store().schedule_delivery_retry(
            "cogd-broker",
            &address.id,
            now_ns().saturating_add(ms_to_ns(delay)),
            message,
        )
    }

    pub async fn run(self: Arc<Self>, mut shutdown: watch::Receiver<bool>) {
        let mut delay = std::time::Duration::ZERO;
        loop {
            tokio::select! {
                _ = tokio::time::sleep(delay) => {},
                _ = self.wake.notified() => {},
                changed = shutdown.changed() => {
                    if changed.is_err() || *shutdown.borrow() {
                        break;
                    }
                    continue;
                }
            }
            if let Err(error) = self.run_once().await {
                eprintln!("cogd broker cycle failed: {error}");
            }
            delay = self.next_wake_delay();
        }
        let mut store = self.lock_store();
        if let Ok(addresses) = store.list_addresses() {
            for address in addresses.iter().filter(|address| !address.is_retired()) {
                let _ = store.release_presence("cogd-broker", &address.id, &self.instance);
            }
        }
    }

    fn lock_store(&self) -> std::sync::MutexGuard<'_, cog_store::Store> {
        self.store
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn next_wake_delay(&self) -> std::time::Duration {
        let now = now_ns();
        let mut deadline = None;
        let store = self.lock_store();
        if let Ok(addresses) = store.list_addresses() {
            for address in addresses.iter().filter(|address| !address.is_retired()) {
                let Ok(status) = store.address_delivery_status(&address.id) else {
                    continue;
                };
                let candidate = match status.state {
                    DeliveryState::Coalescing => status.window.map(|window| window.deliver_after),
                    DeliveryState::RetryWait => status.retry_at,
                    _ => None,
                };
                if let Some(candidate) = candidate {
                    deadline =
                        Some(deadline.map_or(candidate, |current: i64| current.min(candidate)));
                }
                if let (Some(grace_ms), Some(offline_since)) =
                    (self.config.offline_retire_ms, status.offline_since)
                {
                    let retire_at = offline_since.saturating_add(ms_to_ns(grace_ms));
                    deadline = Some(deadline.map_or(retire_at, |current| current.min(retire_at)));
                }
            }
        }
        let fallback = ms_to_ns(self.config.max_delay_ms);
        let wait_ns = deadline
            .map(|deadline| deadline.saturating_sub(now))
            .unwrap_or(fallback)
            .max(1_000_000);
        std::time::Duration::from_nanos(wait_ns as u64)
    }
}

fn now_ns() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos() as i64)
        .unwrap_or(0)
}

fn ms_to_ns(ms: u64) -> i64 {
    i64::try_from(ms.saturating_mul(1_000_000)).unwrap_or(i64::MAX)
}
