//! Handlers for developer-facing routes (`/developer/...`).
//!
//! All routes require a valid `Authority` JWT (actixutils `Auth<Authority>`
//! extractor).  The `sub` claim of the token is treated as the developer's UUID.

use actix_web::{delete, get, patch, post, web, HttpResponse};
use actixutils::{Auth, Authority};
use uuid::Uuid;

use crate::errors::ServiceError;
use crate::models::{CreatePlanRequest, UpdatePlanRequest};
use crate::services::{analytics_service, plan_service, subscription_service};
use crate::state::AppState;

// ─────────────────────────────────────────────
// Plans
// ─────────────────────────────────────────────

/// `POST /developer/plans` — create a new subscription plan.
#[post("/developer/plans")]
pub async fn create_plan(
    auth: Auth<Authority>,
    state: web::Data<AppState>,
    body: web::Json<CreatePlanRequest>,
) -> Result<HttpResponse, ServiceError> {
    let developer_id = auth.0.sub;

    let plan = plan_service::create_plan(&state.db, &developer_id, body.into_inner()).await?;
    Ok(HttpResponse::Created().json(plan))
}

/// `GET /developer/plans` — list the caller's plans with subscriber counts.
#[get("/developer/plans")]
pub async fn list_plans(
    auth: Auth<Authority>,
    state: web::Data<AppState>,
) -> Result<HttpResponse, ServiceError> {
    let developer_id = auth.0.sub;

    let plans = plan_service::list_developer_plans(&state.db, &developer_id).await?;
    Ok(HttpResponse::Ok().json(plans))
}

/// `PATCH /developer/plans/{plan_id}` — partially update a plan.
#[patch("/developer/plans/{plan_id}")]
pub async fn update_plan(
    auth: Auth<Authority>,
    state: web::Data<AppState>,
    path: web::Path<Uuid>,
    body: web::Json<UpdatePlanRequest>,
) -> Result<HttpResponse, ServiceError> {
    let developer_id = auth.0.sub;
    let plan_id = path.into_inner();

    let plan =
        plan_service::update_plan(&state.db, &developer_id, &plan_id, body.into_inner()).await?;
    Ok(HttpResponse::Ok().json(plan))
}

/// `DELETE /developer/plans/{plan_id}` — soft-delete a plan.
#[delete("/developer/plans/{plan_id}")]
pub async fn delete_plan(
    auth: Auth<Authority>,
    state: web::Data<AppState>,
    path: web::Path<Uuid>,
) -> Result<HttpResponse, ServiceError> {
    let developer_id = auth.0.sub;
    let plan_id = path.into_inner();

    plan_service::delete_plan(&state.db, &developer_id, &plan_id).await?;
    Ok(HttpResponse::NoContent().finish())
}

// ─────────────────────────────────────────────
// Analytics & clients
// ─────────────────────────────────────────────

/// `GET /developer/analytics` — aggregated revenue and subscription stats.
#[get("/developer/analytics")]
pub async fn get_analytics(
    auth: Auth<Authority>,
    state: web::Data<AppState>,
) -> Result<HttpResponse, ServiceError> {
    let developer_id = auth.0.sub;

    let analytics = analytics_service::get_developer_analytics(&state.db, &developer_id).await?;
    Ok(HttpResponse::Ok().json(analytics))
}

/// `GET /developer/clients` — list all clients subscribed to any of the
/// developer's plans, grouped by client ID.
#[get("/developer/clients")]
pub async fn list_clients(
    auth: Auth<Authority>,
    state: web::Data<AppState>,
) -> Result<HttpResponse, ServiceError> {
    let developer_id = auth.0.sub;

    let clients = subscription_service::list_developer_clients(&state.db, &developer_id).await?;
    Ok(HttpResponse::Ok().json(clients))
}
