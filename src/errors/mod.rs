//! Centralised error types for the subscriptions service.
//!
//! Every layer returns `ServiceError` which implements `actix_web::ResponseError`
//! so that the `?` operator in handlers produces correct HTTP responses without
//! any boilerplate `match` blocks.

use actix_web::HttpResponse;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ServiceError {
    // ── persistence ──────────────────────────────────────────────────────────
    #[error("database error: {0}")]
    Db(#[from] sqlx::Error),

    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),

    // ── domain ───────────────────────────────────────────────────────────────
    #[error("plan not found")]
    PlanNotFound,

    #[error("subscription not found")]
    SubscriptionNotFound,

    #[error("payment not found")]
    PaymentNotFound,

    /// The caller does not own the resource they tried to modify.
    #[error("forbidden")]
    Forbidden,

    /// Generic bad-request with a caller-visible message.
    #[error("{0}")]
    BadRequest(String),

    /// Returned when a plan update tries to change locked fields while active
    /// subscribers exist.
    #[error("cannot change price or billing_cycle while the plan has active subscribers")]
    LockedFields,

    /// Already subscribed to this plan.
    #[error("already subscribed to this plan")]
    AlreadySubscribed,

    /// Subscription is not in a state that allows the requested transition.
    #[error("invalid subscription state: {0}")]
    InvalidState(String),
}

impl actix_web::ResponseError for ServiceError {
    fn error_response(&self) -> HttpResponse {
        use ServiceError::*;
        match self {
            PlanNotFound | SubscriptionNotFound | PaymentNotFound => {
                HttpResponse::NotFound().json(serde_json::json!({
                    "error": self.to_string()
                }))
            }
            Forbidden => HttpResponse::Forbidden().json(serde_json::json!({
                "error": "forbidden"
            })),
            BadRequest(msg) => HttpResponse::BadRequest().json(serde_json::json!({
                "error": msg
            })),
            LockedFields => HttpResponse::Conflict().json(serde_json::json!({
                "error": self.to_string()
            })),
            AlreadySubscribed => HttpResponse::Conflict().json(serde_json::json!({
                "error": self.to_string()
            })),
            InvalidState(msg) => HttpResponse::UnprocessableEntity().json(serde_json::json!({
                "error": msg
            })),
            Db(e) => {
                tracing::error!("database error: {e}");
                HttpResponse::InternalServerError().json(serde_json::json!({
                    "error": "internal server error"
                }))
            }
            Json(e) => {
                tracing::error!("json error: {e}");
                HttpResponse::InternalServerError().json(serde_json::json!({
                    "error": "internal server error"
                }))
            }
        }
    }
}
