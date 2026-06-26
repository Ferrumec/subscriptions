//! Event bus abstraction for inter-service communication.
//!
//! This module defines the [`EventBus`] trait so that the subscriptions service
//! is decoupled from any concrete transport (in-process channels, NATS, Kafka,
//! or the `typed-eventbus` crate).  The default implementation uses a pair of
//! tokio `broadcast` channels to communicate with the payment service running
//! in the same process (or test binary).
//!
//! ## Flow
//!
//! ```text
//! subscribe()
//!   → emit DebitRequest  →  payment service
//!                           payment service → emit DebitResult
//!   ← recv DebitResult   ←
//!   → activate / fail subscription
//! ```

use async_trait::async_trait;
use std::sync::Arc;
use tokio::sync::broadcast;
use tracing::{debug, warn};

use crate::models::{DebitRequest, DebitResult};

// ─────────────────────────────────────────────
// Trait
// ─────────────────────────────────────────────

/// Abstract event bus used by the subscription service.
///
/// Implement this trait to swap the transport without touching service logic.
#[async_trait]
pub trait EventBus: Send + Sync + 'static {
    /// Publish a debit request to the payment service.
    async fn emit_debit_request(&self, req: DebitRequest) -> Result<(), String>;

    /// Subscribe to debit results emitted by the payment service.
    ///
    /// Returns a receiver that yields one [`DebitResult`] per message.
    fn subscribe_debit_results(&self) -> broadcast::Receiver<DebitResult>;
}

// ─────────────────────────────────────────────
// In-process implementation
// ─────────────────────────────────────────────

/// In-process event bus backed by tokio broadcast channels.
///
/// Both the subscription service and the payment service share a clone of this
/// struct.  The payment service calls [`InProcessBus::emit_debit_result`] after
/// it processes a payment; the subscription service listens via
/// [`EventBus::subscribe_debit_results`].
#[derive(Clone, Debug)]
pub struct InProcessBus {
    /// TX end for `DebitRequest` events (subscriptions → payment).
    debit_req_tx: broadcast::Sender<DebitRequest>,
    /// TX end for `DebitResult` events (payment → subscriptions).
    debit_res_tx: broadcast::Sender<DebitResult>,
}

impl InProcessBus {
    /// Create a new bus with a given channel capacity.
    ///
    /// # Arguments
    /// * `capacity` – maximum number of queued messages before old ones are
    ///   dropped.  128 is a safe default for moderate load.
    pub fn new(capacity: usize) -> Self {
        let (debit_req_tx, _) = broadcast::channel(capacity);
        let (debit_res_tx, _) = broadcast::channel(capacity);
        Self {
            debit_req_tx,
            debit_res_tx,
        }
    }

    /// Used by the **payment service** to subscribe to incoming debit requests.
    pub fn subscribe_debit_requests(&self) -> broadcast::Receiver<DebitRequest> {
        self.debit_req_tx.subscribe()
    }

    /// Used by the **payment service** to publish payment outcomes back.
    pub fn emit_debit_result(&self, result: DebitResult) -> Result<(), String> {
        debug!(?result, "emitting DebitResult");
        self.debit_res_tx
            .send(result)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

#[async_trait]
impl EventBus for InProcessBus {
    async fn emit_debit_request(&self, req: DebitRequest) -> Result<(), String> {
        debug!(?req, "emitting DebitRequest");
        self.debit_req_tx
            .send(req)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    fn subscribe_debit_results(&self) -> broadcast::Receiver<DebitResult> {
        self.debit_res_tx.subscribe()
    }
}

// ─────────────────────────────────────────────
// Shared handle
// ─────────────────────────────────────────────

/// Type-erased, cheaply cloneable event bus handle.
pub type SharedBus = Arc<dyn EventBus>;

/// Convenience constructor.
pub fn in_process_bus(capacity: usize) -> InProcessBus {
    InProcessBus::new(capacity)
}

// ─────────────────────────────────────────────
// Background task: debit result listener
// ─────────────────────────────────────────────

/// Spawn a background task that listens for [`DebitResult`] events and
/// forwards them to the subscription service's payment handler.
///
/// `on_result` is called for every event received; it should update the
/// payment and subscription rows in the database.
pub fn spawn_debit_result_listener<F, Fut>(bus: Arc<dyn EventBus>, on_result: F)
where
    F: Fn(DebitResult) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    let mut rx = bus.subscribe_debit_results();
    tokio::spawn(async move {
        loop {
            match rx.recv().await {
                Ok(result) => on_result(result).await,
                Err(broadcast::error::RecvError::Lagged(n)) => {
                    warn!(
                        skipped = n,
                        "debit result listener lagged — some events dropped"
                    );
                }
                Err(broadcast::error::RecvError::Closed) => {
                    debug!("debit result channel closed, listener exiting");
                    break;
                }
            }
        }
    });
}
