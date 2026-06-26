//! Shared application state injected into every Actix-web handler via
//! `web::Data<AppState>`.

use sqlx::{Pool, Sqlite};
use std::sync::Arc;

use crate::events::EventBus;

/// All resources that handlers need access to.
pub struct AppState {
    pub db: Pool<Sqlite>,
    pub bus: Arc<dyn EventBus>,
}
