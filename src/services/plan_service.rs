//! Plan management service.
//!
//! Enforces business rules on top of the raw DB layer:
//! - Developers can only modify plans they own.
//! - `price` and `billing_cycle` are locked once active subscribers exist.
//! - Deletion is a soft-delete (sets `is_active = false`).

use sqlx::{Pool, Sqlite};
use uuid::Uuid;

use crate::db;
use crate::errors::ServiceError;
use crate::models::{CreatePlanRequest, PlanResponse, PlanWithStats, UpdatePlanRequest};

/// Create a new subscription plan owned by `developer_id`.
pub async fn create_plan(
    db: &Pool<Sqlite>,
    developer_id: &Uuid,
    req: CreatePlanRequest,
) -> Result<PlanResponse, ServiceError> {
    if req.name.trim().is_empty() {
        return Err(ServiceError::BadRequest("name must not be empty".into()));
    }
    if req.price <= 0.0 {
        return Err(ServiceError::BadRequest("price must be positive".into()));
    }

    let price_cents = (req.price * 100.0).round() as i64;
    let tier_s = format!("{:?}", req.tier).to_lowercase();
    let cycle_s = format!("{:?}", req.billing_cycle).to_lowercase();
    let access_json = serde_json::to_string(&req.service_access)?;
    let id = Uuid::new_v4();

    let row = db::insert_plan(
        db,
        &id,
        developer_id,
        &req.name,
        &tier_s,
        &req.description,
        price_cents,
        &cycle_s,
        &access_json,
    )
    .await?;

    Ok(row.into_response())
}

/// List all plans owned by a developer with live subscriber counts.
pub async fn list_developer_plans(
    db: &Pool<Sqlite>,
    developer_id: &Uuid,
) -> Result<Vec<PlanWithStats>, ServiceError> {
    let pairs = db::get_plans_for_developer(db, developer_id).await?;
    Ok(pairs
        .into_iter()
        .map(|(row, count)| PlanWithStats {
            plan: row.into_response(),
            active_subscriptions: count,
        })
        .collect())
}

/// List all active plans (for client browsing).
pub async fn list_available_plans(db: &Pool<Sqlite>) -> Result<Vec<PlanResponse>, ServiceError> {
    let rows = db::get_active_plans(db).await?;
    Ok(rows.into_iter().map(|r| r.into_response()).collect())
}

/// Update a plan.  Verifies ownership and locked-field rules.
pub async fn update_plan(
    db: &Pool<Sqlite>,
    developer_id: &Uuid,
    plan_id: &Uuid,
    req: UpdatePlanRequest,
) -> Result<PlanResponse, ServiceError> {
    // Ownership check
    let existing = db::get_plan_by_id(db, plan_id).await?;
    let owner = Uuid::parse_str(&existing.developer_id)
        .map_err(|_| ServiceError::Db(sqlx::Error::Decode("invalid developer_id uuid".into())))?;
    if owner != *developer_id {
        return Err(ServiceError::Forbidden);
    }

    // Locked-field check: price / billing_cycle cannot change while there are
    // active subscribers.
    let wants_locked = req.price.is_some() || req.billing_cycle.is_some();
    if wants_locked {
        let count = db::count_active_subs_for_plan(db, plan_id).await?;
        if count > 0 {
            return Err(ServiceError::LockedFields);
        }
    }

    // Validate new values if supplied.
    if let Some(ref name) = req.name {
        if name.trim().is_empty() {
            return Err(ServiceError::BadRequest("name must not be empty".into()));
        }
    }
    if let Some(price) = req.price {
        if price <= 0.0 {
            return Err(ServiceError::BadRequest("price must be positive".into()));
        }
    }

    let price_cents = req.price.map(|p| (p * 100.0).round() as i64);
    let tier_s = req.tier.as_ref().map(|t| format!("{:?}", t).to_lowercase());
    let cycle_s = req
        .billing_cycle
        .as_ref()
        .map(|c| format!("{:?}", c).to_lowercase());
    let access_json = req
        .service_access
        .as_ref()
        .map(|a| serde_json::to_string(a))
        .transpose()?;

    let row = db::update_plan(
        db,
        plan_id,
        req.name.as_deref(),
        tier_s.as_deref(),
        req.description.as_deref(),
        price_cents,
        cycle_s.as_deref(),
        access_json.as_deref(),
        req.is_active,
    )
    .await?;

    Ok(row.into_response())
}

/// Soft-delete a plan (sets `is_active = false`).  Verifies ownership.
pub async fn delete_plan(
    db: &Pool<Sqlite>,
    developer_id: &Uuid,
    plan_id: &Uuid,
) -> Result<(), ServiceError> {
    let existing = db::get_plan_by_id(db, plan_id).await?;
    let owner = Uuid::parse_str(&existing.developer_id)
        .map_err(|_| ServiceError::Db(sqlx::Error::Decode("invalid developer_id uuid".into())))?;
    if owner != *developer_id {
        return Err(ServiceError::Forbidden);
    }
    db::deactivate_plan(db, plan_id).await
}
