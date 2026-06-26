//! Handlers for client-facing routes (`/client/...`).
//!
//! All routes require a valid `Identity` JWT (actixutils `Auth<Identity>`
//! extractor).  The `sub` claim is the client's UUID.

use actix_web::{delete, get, post, web, HttpResponse};
use actixutils::{Auth, Identity};
use uuid::Uuid;

use crate::errors::ServiceError;
use crate::models::SubscribeRequest;
use crate::services::{analytics_service, plan_service, subscription_service};
use crate::state::AppState;

/// `GET /client/plans` — browse all active plans.
#[get("/client/plans")]
pub async fn list_available_plans(
    _auth: Auth<Identity>,
    state: web::Data<AppState>,
) -> Result<HttpResponse, ServiceError> {
    let plans = plan_service::list_available_plans(&state.db).await?;
    Ok(HttpResponse::Ok().json(plans))
}

/// `POST /client/subscribe` — subscribe to a plan.
///
/// Returns the new subscription in `pending` state.  It transitions to
/// `active` once the payment service confirms the debit.
#[post("/client/subscribe")]
pub async fn subscribe(
    auth: Auth<Identity>,
    state: web::Data<AppState>,
    body: web::Json<SubscribeRequest>,
) -> Result<HttpResponse, ServiceError> {
    let client_id = auth.0.sub;

    let sub = subscription_service::subscribe(&state.db, &state.bus, &client_id, body.into_inner())
        .await?;
    Ok(HttpResponse::Created().json(sub))
}

/// `GET /client/subscriptions` — list all subscriptions for the caller.
#[get("/client/subscriptions")]
pub async fn list_subscriptions(
    auth: Auth<Identity>,
    state: web::Data<AppState>,
) -> Result<HttpResponse, ServiceError> {
    let client_id = auth.0.sub;

    let subs = subscription_service::list_client_subscriptions(&state.db, &client_id).await?;
    Ok(HttpResponse::Ok().json(subs))
}

/// `DELETE /client/subscriptions/{sub_id}` — cancel a subscription.
#[delete("/client/subscriptions/{sub_id}")]
pub async fn cancel_subscription(
    auth: Auth<Identity>,
    state: web::Data<AppState>,
    path: web::Path<Uuid>,
) -> Result<HttpResponse, ServiceError> {
    let client_id = auth.0.sub;
    let sub_id = path.into_inner();

    subscription_service::cancel_subscription(&state.db, &client_id, &sub_id).await?;
    Ok(HttpResponse::NoContent().finish())
}

/// `GET /client/payments` — payment history for the caller.
#[get("/client/payments")]
pub async fn payment_history(
    auth: Auth<Identity>,
    state: web::Data<AppState>,
) -> Result<HttpResponse, ServiceError> {
    let client_id = auth.0.sub;

    let payments = analytics_service::get_payment_history(&state.db, &client_id).await?;
    Ok(HttpResponse::Ok().json(payments))
}
