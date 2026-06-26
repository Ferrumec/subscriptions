//! Integration tests for the subscription and payment flow.

mod helpers;

use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::broadcast;
use uuid::Uuid;

use subscriptions::errors::ServiceError;
use subscriptions::events::{in_process_bus, EventBus, InProcessBus};
use subscriptions::models::{BillingCycle, CreatePlanRequest, DebitResult, SubscribeRequest, Tier};
use subscriptions::services::{plan_service, subscription_service};

async fn seed_plan(
    db: &sqlx::Pool<sqlx::Sqlite>,
    dev_id: &Uuid,
    price: f64,
    cycle: BillingCycle,
) -> subscriptions::models::PlanResponse {
    plan_service::create_plan(
        db,
        dev_id,
        CreatePlanRequest {
            name: "Seed Plan".into(),
            tier: Tier::Pro,
            description: "desc".into(),
            price,
            billing_cycle: cycle,
            service_access: HashMap::new(),
        },
    )
    .await
    .unwrap()
}

// ─────────────────────────────────────────────
// subscribe
// ─────────────────────────────────────────────

#[tokio::test]
async fn test_subscribe_creates_pending_subscription() {
    let db = helpers::test_db().await;
    let bus = in_process_bus(16);
    let bus_arc: Arc<dyn EventBus> = Arc::new(bus.clone());

    let dev_id = Uuid::new_v4();
    let client_id = Uuid::new_v4();
    let plan = seed_plan(&db, &dev_id, 9.99, BillingCycle::Monthly).await;

    let sub = subscription_service::subscribe(
        &db,
        &bus_arc,
        &client_id,
        SubscribeRequest { plan_id: plan.id },
    )
    .await
    .unwrap();

    assert_eq!(sub.status, "pending");
    assert_eq!(sub.client_id, client_id);
    assert_eq!(sub.plan_id, plan.id);
}

#[tokio::test]
async fn test_subscribe_emits_debit_request() {
    let db = helpers::test_db().await;
    let bus = in_process_bus(16);
    let mut rx = bus.subscribe_debit_requests();
    let bus_arc: Arc<dyn EventBus> = Arc::new(bus.clone());

    let dev_id = Uuid::new_v4();
    let client_id = Uuid::new_v4();
    let plan = seed_plan(&db, &dev_id, 9.99, BillingCycle::Monthly).await;

    subscription_service::subscribe(
        &db,
        &bus_arc,
        &client_id,
        SubscribeRequest { plan_id: plan.id },
    )
    .await
    .unwrap();

    let req = rx.try_recv().expect("no debit request emitted");
    assert_eq!(req.client_id, client_id);
    assert_eq!(req.amount_cents, 999); // $9.99
}

#[tokio::test]
async fn test_subscribe_prevents_duplicate() {
    let db = helpers::test_db().await;
    let bus = in_process_bus(16);
    let bus_arc: Arc<dyn EventBus> = Arc::new(bus.clone());

    let dev_id = Uuid::new_v4();
    let client_id = Uuid::new_v4();
    let plan = seed_plan(&db, &dev_id, 9.99, BillingCycle::Monthly).await;

    // First subscription + simulate payment success to make it active.
    let sub = subscription_service::subscribe(
        &db,
        &bus_arc,
        &client_id,
        SubscribeRequest { plan_id: plan.id },
    )
    .await
    .unwrap();

    let payment_row: subscriptions::db::PaymentWithPlan = sqlx::query_as!(
        subscriptions::db::PaymentWithPlan,
        "SELECT pay.id, pay.subscription_id, p.name AS plan_name, pay.amount_cents, pay.status, pay.created_at
         FROM payments pay
         JOIN subscriptions s ON s.id = pay.subscription_id
         JOIN subscription_plans p ON p.id = s.plan_id
         WHERE pay.subscription_id = ?",
        sub.id as _
    )
    .fetch_one(&db)
    .await
    .unwrap();

    subscription_service::handle_debit_result(
        &db,
        DebitResult {
            payment_id: payment_row.id.parse().unwrap(),
            subscription_id: sub.id,
            success: true,
            external_ref: None,
        },
    )
    .await
    .unwrap();

    // Second subscription attempt should fail.
    let err = subscription_service::subscribe(
        &db,
        &bus_arc,
        &client_id,
        SubscribeRequest { plan_id: plan.id },
    )
    .await
    .expect_err("should reject duplicate subscription");

    assert!(matches!(err, ServiceError::AlreadySubscribed));
}

#[tokio::test]
async fn test_subscribe_to_inactive_plan_fails() {
    let db = helpers::test_db().await;
    let bus = in_process_bus(16);
    let bus_arc: Arc<dyn EventBus> = Arc::new(bus.clone());

    let dev_id = Uuid::new_v4();
    let client_id = Uuid::new_v4();
    let plan = seed_plan(&db, &dev_id, 9.99, BillingCycle::Monthly).await;

    // Deactivate the plan.
    plan_service::delete_plan(&db, &dev_id, &plan.id)
        .await
        .unwrap();

    let err = subscription_service::subscribe(
        &db,
        &bus_arc,
        &client_id,
        SubscribeRequest { plan_id: plan.id },
    )
    .await
    .expect_err("should reject inactive plan");

    assert!(matches!(err, ServiceError::BadRequest(_)));
}

// ─────────────────────────────────────────────
// handle_debit_result
// ─────────────────────────────────────────────

#[tokio::test]
async fn test_handle_debit_result_activates_subscription() {
    let db = helpers::test_db().await;
    let bus = in_process_bus(16);
    let bus_arc: Arc<dyn EventBus> = Arc::new(bus.clone());

    let dev_id = Uuid::new_v4();
    let client_id = Uuid::new_v4();
    let plan = seed_plan(&db, &dev_id, 5.0, BillingCycle::Monthly).await;

    let sub = subscription_service::subscribe(
        &db,
        &bus_arc,
        &client_id,
        SubscribeRequest { plan_id: plan.id },
    )
    .await
    .unwrap();

    // Get the payment row created during subscribe.
    let payment_id: String = sqlx::query_scalar!(
        "SELECT id FROM payments WHERE subscription_id = ?",
        sub.id as _
    )
    .fetch_one(&db)
    .await
    .unwrap();

    subscription_service::handle_debit_result(
        &db,
        DebitResult {
            payment_id: payment_id.parse().unwrap(),
            subscription_id: sub.id,
            success: true,
            external_ref: Some("ext_ref_123".into()),
        },
    )
    .await
    .unwrap();

    // Subscription should now be active.
    let subs = subscription_service::list_client_subscriptions(&db, &client_id)
        .await
        .unwrap();
    assert_eq!(subs[0].status, "active");
    assert!(subs[0].is_active);
}

#[tokio::test]
async fn test_handle_debit_result_cancels_on_failure() {
    let db = helpers::test_db().await;
    let bus = in_process_bus(16);
    let bus_arc: Arc<dyn EventBus> = Arc::new(bus.clone());

    let dev_id = Uuid::new_v4();
    let client_id = Uuid::new_v4();
    let plan = seed_plan(&db, &dev_id, 5.0, BillingCycle::Monthly).await;

    let sub = subscription_service::subscribe(
        &db,
        &bus_arc,
        &client_id,
        SubscribeRequest { plan_id: plan.id },
    )
    .await
    .unwrap();

    let payment_id: String = sqlx::query_scalar!(
        "SELECT id FROM payments WHERE subscription_id = ?",
        sub.id as _
    )
    .fetch_one(&db)
    .await
    .unwrap();

    subscription_service::handle_debit_result(
        &db,
        DebitResult {
            payment_id: payment_id.parse().unwrap(),
            subscription_id: sub.id,
            success: false,
            external_ref: None,
        },
    )
    .await
    .unwrap();

    let subs = subscription_service::list_client_subscriptions(&db, &client_id)
        .await
        .unwrap();
    assert_eq!(subs[0].status, "cancelled");
}

// ─────────────────────────────────────────────
// cancel_subscription
// ─────────────────────────────────────────────

#[tokio::test]
async fn test_cancel_subscription_by_owner() {
    let db = helpers::test_db().await;
    let bus = in_process_bus(16);
    let bus_arc: Arc<dyn EventBus> = Arc::new(bus.clone());

    let dev_id = Uuid::new_v4();
    let client_id = Uuid::new_v4();
    let plan = seed_plan(&db, &dev_id, 5.0, BillingCycle::Monthly).await;

    let sub = subscription_service::subscribe(
        &db,
        &bus_arc,
        &client_id,
        SubscribeRequest { plan_id: plan.id },
    )
    .await
    .unwrap();

    subscription_service::cancel_subscription(&db, &client_id, &sub.id)
        .await
        .unwrap();

    let subs = subscription_service::list_client_subscriptions(&db, &client_id)
        .await
        .unwrap();
    assert_eq!(subs[0].status, "cancelled");
}

#[tokio::test]
async fn test_cancel_subscription_wrong_owner_is_forbidden() {
    let db = helpers::test_db().await;
    let bus = in_process_bus(16);
    let bus_arc: Arc<dyn EventBus> = Arc::new(bus.clone());

    let dev_id = Uuid::new_v4();
    let client_id = Uuid::new_v4();
    let other_client = Uuid::new_v4();
    let plan = seed_plan(&db, &dev_id, 5.0, BillingCycle::Monthly).await;

    let sub = subscription_service::subscribe(
        &db,
        &bus_arc,
        &client_id,
        SubscribeRequest { plan_id: plan.id },
    )
    .await
    .unwrap();

    let err = subscription_service::cancel_subscription(&db, &other_client, &sub.id)
        .await
        .expect_err("should be forbidden");

    assert!(matches!(err, ServiceError::Forbidden));
}

// ─────────────────────────────────────────────
// yearly billing window
// ─────────────────────────────────────────────

#[tokio::test]
async fn test_yearly_subscription_end_date_is_365_days() {
    let db = helpers::test_db().await;
    let bus = in_process_bus(16);
    let bus_arc: Arc<dyn EventBus> = Arc::new(bus.clone());

    let dev_id = Uuid::new_v4();
    let client_id = Uuid::new_v4();
    let plan = seed_plan(&db, &dev_id, 99.0, BillingCycle::Yearly).await;

    let sub = subscription_service::subscribe(
        &db,
        &bus_arc,
        &client_id,
        SubscribeRequest { plan_id: plan.id },
    )
    .await
    .unwrap();

    let duration = sub.end_date - sub.start_date;
    assert_eq!(duration.num_days(), 365);
}
