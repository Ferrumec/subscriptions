//! # subscriptions
//!
//! Subscription management service for the Ferrumec ecosystem.
//!
//! ## Architecture
//!
//! ```text
//! ┌──────────────────────────────────────────────────┐
//! │  Actix-web handlers  (handlers/)                 │
//! │  Auth via actixutils Auth<Authority/Identity>    │
//! └────────────────────┬─────────────────────────────┘
//!                      │
//! ┌────────────────────▼─────────────────────────────┐
//! │  Service layer  (services/)                      │
//! │  Business rules, locked-field checks, grouping   │
//! └────────────────────┬─────────────────────────────┘
//!                      │
//! ┌────────────────────▼─────────────────────────────┐
//! │  DB layer  (db/)                                 │
//! │  All SQL, JOIN-based queries (no N+1)            │
//! └────────────────────┬─────────────────────────────┘
//!                      │  SQLite via sqlx
//! ┌────────────────────▼─────────────────────────────┐
//! │  subscriptions.db                                │
//! └──────────────────────────────────────────────────┘
//!
//! Payment flow (event bus):
//!   subscribe() ──DebitRequest──▶ payment service
//!                ◀─DebitResult── payment service
//!   handle_debit_result() activates or cancels the subscription
//! ```
//!
//! ## Modules
//!
//! * [`db`] — raw SQL queries (no business logic).
//! * [`models`] — domain types, DB row types, request/response shapes.
//! * [`services`] — business logic: plan management, subscriptions, analytics.
//! * [`handlers`] — Actix-web request handlers and route registration.
//! * [`events`] — event bus abstraction and in-process implementation.
//! * [`errors`] — unified `ServiceError` type with `ResponseError` impl.
//! * [`state`] — shared `AppState` (DB pool + event bus handle).

pub mod db;
pub mod errors;
pub mod events;
pub mod handlers;
pub mod models;
pub mod services;
pub mod state;

use sqlx::{sqlite::SqlitePoolOptions, Pool, Sqlite};
use std::sync::Arc;
use tracing::info;

use events::{EventBus, InProcessBus};
use services::subscription_service::handle_debit_result;
use state::AppState;

/// Initialise a SQLite connection pool and run pending migrations.
pub async fn build_db(database_url: &str) -> anyhow::Result<Pool<Sqlite>> {
    let pool = SqlitePoolOptions::new()
        .max_connections(5)
        .connect(database_url)
        .await?;

    sqlx::migrate!("./migrations").run(&pool).await?;
    info!("database migrations applied");
    Ok(pool)
}

/// Build the shared [`AppState`] and wire up the background debit-result
/// listener.
///
/// Returns `(AppState, InProcessBus)`.  The caller should pass the
/// `InProcessBus` to the payment service so it can emit results.
pub fn build_state(db: Pool<Sqlite>, bus: InProcessBus) -> (AppState, InProcessBus) {
    let bus_arc: Arc<dyn EventBus> = Arc::new(bus.clone());

    // Spawn the background task that listens for debit results from the
    // payment service and updates subscription/payment rows accordingly.
    let db_clone = db.clone();
    events::spawn_debit_result_listener(bus_arc.clone(), move |result| {
        let db = db_clone.clone();
        async move {
            if let Err(e) = handle_debit_result(&db, result).await {
                tracing::error!("handle_debit_result failed: {e}");
            }
        }
    });

    let state = AppState { db, bus: bus_arc };
    (state, bus)
}
