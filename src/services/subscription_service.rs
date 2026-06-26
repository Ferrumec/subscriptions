//! Subscription lifecycle service.
//!
//! Handles the full subscribe→pay→activate flow:
//!
//! 1. Client calls `subscribe` → a `pending` subscription + `pending` payment
//!    row are created.
//! 2. A [`DebitRequest`] is emitted on the event bus.
//! 3. The payment service processes the debit and emits a [`DebitResult`].
//! 4. [`handle_debit_result`] is called by the background listener and either
//!    activates or fails the subscription.

use chrono::Utc;
use sqlx::{Pool, Sqlite};
use std::sync::Arc;
use uuid::Uuid;

use crate::db;
use crate::errors::ServiceError;
use crate::events::EventBus;
use crate::models::{
    ClientEntry, ClientSubEntry, DebitRequest, DebitResult, PaymentStatus, SubscribeRequest,
    SubscriptionResponse, SubscriptionStatus,
};

/// Subscribe a client to a plan.
///
/// Creates `pending` subscription + `pending` payment rows, then fires a
/// [`DebitRequest`] onto the event bus.  The subscription becomes `active`
/// only after [`handle_debit_result`] receives a successful [`DebitResult`].
pub async fn subscribe(
    db: &Pool<Sqlite>,
    bus: &Arc<dyn EventBus>,
    client_id: &Uuid,
    req: SubscribeRequest,
) -> Result<SubscriptionResponse, ServiceError> {
    // Plan must exist and be active.
    let plan = db::get_plan_by_id(db, &req.plan_id).await?;
    if !plan.is_active {
        return Err(ServiceError::BadRequest(
            "this plan is no longer available".into(),
        ));
    }

    // Prevent duplicate active subscriptions.
    if db::has_active_subscription(db, client_id, &req.plan_id).await? {
        return Err(ServiceError::AlreadySubscribed);
    }

    // Compute subscription window.
    let start = Utc::now();
    let end = match plan.billing_cycle.as_str() {
        "yearly" => start + chrono::Duration::days(365),
        _ => start + chrono::Duration::days(30),
    };

    // Persist subscription (pending).
    let sub_id = Uuid::new_v4();
    let sub = db::insert_subscription(db, &sub_id, client_id, &req.plan_id, &start, &end).await?;

    // Persist payment (pending).
    let payment_id = Uuid::new_v4();
    db::insert_payment(db, &payment_id, client_id, &sub_id, plan.price_cents).await?;

    // Fire debit request onto the event bus.
    let debit = DebitRequest {
        payment_id,
        subscription_id: sub_id,
        client_id: *client_id,
        amount_cents: plan.price_cents,
    };
    bus.emit_debit_request(debit)
        .await
        .map_err(|e| ServiceError::BadRequest(format!("event bus error: {e}")))?;

    // Return the subscription in its current `pending` state.
    Ok(SubscriptionResponse {
        id: Uuid::parse_str(&sub.id).unwrap_or_default(),
        client_id: *client_id,
        plan_id: req.plan_id,
        plan_name: plan.name,
        developer_id: Uuid::parse_str(&plan.developer_id).unwrap_or_default(),
        status: sub.status,
        start_date: sub.start_date.parse().unwrap_or_default(),
        end_date: sub.end_date.parse().unwrap_or_default(),
        price: plan.price_cents as f64 / 100.0,
        billing_cycle: plan.billing_cycle,
        is_active: false,
    })
}

/// Cancel an active subscription.  Only the owning client can cancel.
pub async fn cancel_subscription(
    db: &Pool<Sqlite>,
    client_id: &Uuid,
    sub_id: &Uuid,
) -> Result<(), ServiceError> {
    let sub = db::get_subscription_by_id(db, sub_id).await?;

    let owner = Uuid::parse_str(&sub.client_id)
        .map_err(|_| ServiceError::Db(sqlx::Error::Decode("invalid client_id uuid".into())))?;
    if owner != *client_id {
        return Err(ServiceError::Forbidden);
    }

    if sub.status != "active" && sub.status != "pending" {
        return Err(ServiceError::InvalidState(format!(
            "cannot cancel a subscription with status '{}'",
            sub.status
        )));
    }

    db::update_subscription_status(db, sub_id, SubscriptionStatus::Cancelled).await
}

/// Fetch all subscriptions for a client with plan details joined in.
pub async fn list_client_subscriptions(
    db: &Pool<Sqlite>,
    client_id: &Uuid,
) -> Result<Vec<SubscriptionResponse>, ServiceError> {
    let rows = db::get_subscriptions_for_client(db, client_id).await?;
    Ok(rows
        .into_iter()
        .map(|r| SubscriptionResponse {
            id: Uuid::parse_str(&r.id).unwrap_or_default(),
            client_id: Uuid::parse_str(&r.client_id).unwrap_or_default(),
            plan_id: Uuid::parse_str(&r.plan_id).unwrap_or_default(),
            plan_name: r.plan_name,
            developer_id: Uuid::parse_str(&r.developer_id).unwrap_or_default(),
            status: r.status,
            start_date: r.start_date.parse().unwrap_or_default(),
            end_date: r.end_date.parse().unwrap_or_default(),
            price: r.price_cents as f64 / 100.0,
            billing_cycle: r.billing_cycle,
            is_active: r.is_active,
        })
        .collect())
}

/// Fetch all clients subscribed to any of a developer's plans, grouped by
/// client ID.
pub async fn list_developer_clients(
    db: &Pool<Sqlite>,
    developer_id: &Uuid,
) -> Result<Vec<ClientEntry>, ServiceError> {
    let rows = db::get_clients_for_developer(db, developer_id).await?;

    // Group rows by client_id without a second DB round-trip.
    let mut map: indexmap::IndexMap<String, Vec<ClientSubEntry>> = indexmap::IndexMap::new();
    for r in rows {
        let entry = ClientSubEntry {
            plan_name: r.plan_name,
            status: r.status,
            start_date: r.start_date.parse().unwrap_or_default(),
            end_date: r.end_date.parse().unwrap_or_default(),
            amount: r.price_cents as f64 / 100.0,
        };
        map.entry(r.client_id).or_default().push(entry);
    }

    Ok(map
        .into_iter()
        .map(|(client_id, subs)| ClientEntry {
            client_id: Uuid::parse_str(&client_id).unwrap_or_default(),
            subscriptions: subs,
        })
        .collect())
}

/// Called by the background event listener when a [`DebitResult`] arrives.
///
/// Activates the subscription on success, marks it failed on failure.
pub async fn handle_debit_result(
    db: &Pool<Sqlite>,
    result: DebitResult,
) -> Result<(), ServiceError> {
    if result.success {
        db::update_payment_status(
            db,
            &result.payment_id,
            PaymentStatus::Success,
            result.external_ref.as_deref(),
        )
        .await?;
        db::update_subscription_status(db, &result.subscription_id, SubscriptionStatus::Active)
            .await?;
    } else {
        db::update_payment_status(db, &result.payment_id, PaymentStatus::Failed, None).await?;
        db::update_subscription_status(db, &result.subscription_id, SubscriptionStatus::Cancelled)
            .await?;
    }
    Ok(())
}
