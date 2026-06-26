//! Integration tests for the analytics service.

mod helpers;

use std::collections::HashMap;
use std::sync::Arc;
use uuid::Uuid;

use subscriptions::events::{in_process_bus, EventBus};
use subscriptions::models::{BillingCycle, CreatePlanRequest, DebitResult, SubscribeRequest, Tier};
use subscriptions::services::{analytics_service, plan_service, subscription_service};

async fn full_subscribe_and_pay(
    db: &sqlx::Pool<sqlx::Sqlite>,
    bus_arc: &Arc<dyn EventBus>,
    client_id: &Uuid,
    plan_id: &Uuid,
) {
    let sub = subscription_service::subscribe(
        db,
        bus_arc,
        client_id,
        SubscribeRequest { plan_id: *plan_id },
    )
    .await
    .unwrap();

    let payment_id: String = sqlx::query_scalar!(
        "SELECT id FROM payments WHERE subscription_id = ?",
        sub.id as _
    )
    .fetch_one(db)
    .await
    .unwrap();

    subscription_service::handle_debit_result(
        db,
        DebitResult {
            payment_id: payment_id.parse().unwrap(),
            subscription_id: sub.id,
            success: true,
            external_ref: None,
        },
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn test_analytics_counts_and_revenue() {
    let db = helpers::test_db().await;
    let bus = in_process_bus(16);
    let bus_arc: Arc<dyn EventBus> = Arc::new(bus.clone());

    let dev_id = Uuid::new_v4();

    let plan = plan_service::create_plan(
        &db,
        &dev_id,
        CreatePlanRequest {
            name: "Analytics Plan".into(),
            tier: Tier::Premium,
            description: "desc".into(),
            price: 20.0,
            billing_cycle: BillingCycle::Monthly,
            service_access: HashMap::new(),
        },
    )
    .await
    .unwrap();

    // Subscribe two clients.
    full_subscribe_and_pay(&db, &bus_arc, &Uuid::new_v4(), &plan.id).await;
    full_subscribe_and_pay(&db, &bus_arc, &Uuid::new_v4(), &plan.id).await;

    let analytics = analytics_service::get_developer_analytics(&db, &dev_id)
        .await
        .unwrap();

    assert_eq!(analytics.total_plans, 1);
    assert_eq!(analytics.total_subscriptions, 2);
    assert_eq!(analytics.active_subscriptions, 2);
    // Two successful payments of $20.00 each.
    assert!((analytics.total_revenue - 40.0).abs() < 0.001);
}

#[tokio::test]
async fn test_analytics_excludes_other_developer() {
    let db = helpers::test_db().await;
    let bus = in_process_bus(16);
    let bus_arc: Arc<dyn EventBus> = Arc::new(bus.clone());

    let dev_a = Uuid::new_v4();
    let dev_b = Uuid::new_v4();

    let plan_a = plan_service::create_plan(
        &db,
        &dev_a,
        CreatePlanRequest {
            name: "A Plan".into(),
            tier: Tier::Basic,
            description: "desc".into(),
            price: 5.0,
            billing_cycle: BillingCycle::Monthly,
            service_access: HashMap::new(),
        },
    )
    .await
    .unwrap();

    let plan_b = plan_service::create_plan(
        &db,
        &dev_b,
        CreatePlanRequest {
            name: "B Plan".into(),
            tier: Tier::Basic,
            description: "desc".into(),
            price: 10.0,
            billing_cycle: BillingCycle::Monthly,
            service_access: HashMap::new(),
        },
    )
    .await
    .unwrap();

    full_subscribe_and_pay(&db, &bus_arc, &Uuid::new_v4(), &plan_a.id).await;
    full_subscribe_and_pay(&db, &bus_arc, &Uuid::new_v4(), &plan_b.id).await;

    let analytics_a = analytics_service::get_developer_analytics(&db, &dev_a)
        .await
        .unwrap();

    // dev_a should only see their own $5 revenue.
    assert_eq!(analytics_a.total_plans, 1);
    assert!((analytics_a.total_revenue - 5.0).abs() < 0.001);
}

#[tokio::test]
async fn test_payment_history_includes_plan_name() {
    let db = helpers::test_db().await;
    let bus = in_process_bus(16);
    let bus_arc: Arc<dyn EventBus> = Arc::new(bus.clone());

    let dev_id = Uuid::new_v4();
    let client_id = Uuid::new_v4();

    let plan = plan_service::create_plan(
        &db,
        &dev_id,
        CreatePlanRequest {
            name: "Named Plan".into(),
            tier: Tier::Pro,
            description: "desc".into(),
            price: 15.0,
            billing_cycle: BillingCycle::Monthly,
            service_access: HashMap::new(),
        },
    )
    .await
    .unwrap();

    full_subscribe_and_pay(&db, &bus_arc, &client_id, &plan.id).await;

    let history = analytics_service::get_payment_history(&db, &client_id)
        .await
        .unwrap();

    assert_eq!(history.len(), 1);
    assert_eq!(history[0].plan_name, "Named Plan");
    assert_eq!(history[0].status, "success");
    assert!((history[0].amount - 15.0).abs() < 0.001);
}
