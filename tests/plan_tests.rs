//! Integration tests for the plan service.

mod helpers;

use std::collections::HashMap;
use uuid::Uuid;

use subscriptions::models::{BillingCycle, CreatePlanRequest, Tier, UpdatePlanRequest};
use subscriptions::services::plan_service;

fn make_plan_req(price: f64) -> CreatePlanRequest {
    CreatePlanRequest {
        name: "Test Plan".into(),
        tier: Tier::Basic,
        description: "A test plan".into(),
        price,
        billing_cycle: BillingCycle::Monthly,
        service_access: HashMap::from([("api".into(), true)]),
    }
}

// ─────────────────────────────────────────────
// create_plan
// ─────────────────────────────────────────────

#[tokio::test]
async fn test_create_plan_success() {
    let db = helpers::test_db().await;
    let dev_id = Uuid::new_v4();

    let plan = plan_service::create_plan(&db, &dev_id, make_plan_req(9.99))
        .await
        .expect("create_plan failed");

    assert_eq!(plan.name, "Test Plan");
    assert_eq!(plan.price, 9.99);
    assert_eq!(plan.billing_cycle, "monthly");
    assert!(plan.is_active);
    assert_eq!(plan.developer_id, dev_id);
}

#[tokio::test]
async fn test_create_plan_rejects_empty_name() {
    let db = helpers::test_db().await;
    let dev_id = Uuid::new_v4();
    let mut req = make_plan_req(9.99);
    req.name = "  ".into();

    let err = plan_service::create_plan(&db, &dev_id, req)
        .await
        .expect_err("should have rejected empty name");

    assert!(matches!(
        err,
        subscriptions::errors::ServiceError::BadRequest(_)
    ));
}

#[tokio::test]
async fn test_create_plan_rejects_zero_price() {
    let db = helpers::test_db().await;
    let err = plan_service::create_plan(&db, &Uuid::new_v4(), make_plan_req(0.0))
        .await
        .expect_err("should reject price <= 0");

    assert!(matches!(
        err,
        subscriptions::errors::ServiceError::BadRequest(_)
    ));
}

// ─────────────────────────────────────────────
// list_developer_plans
// ─────────────────────────────────────────────

#[tokio::test]
async fn test_list_developer_plans_only_own() {
    let db = helpers::test_db().await;
    let dev_a = Uuid::new_v4();
    let dev_b = Uuid::new_v4();

    plan_service::create_plan(&db, &dev_a, make_plan_req(5.0))
        .await
        .unwrap();
    plan_service::create_plan(&db, &dev_a, make_plan_req(10.0))
        .await
        .unwrap();
    plan_service::create_plan(&db, &dev_b, make_plan_req(7.0))
        .await
        .unwrap();

    let plans = plan_service::list_developer_plans(&db, &dev_a)
        .await
        .unwrap();
    assert_eq!(plans.len(), 2);
    assert!(plans.iter().all(|p| p.plan.developer_id == dev_a));
}

// ─────────────────────────────────────────────
// update_plan
// ─────────────────────────────────────────────

#[tokio::test]
async fn test_update_plan_name_succeeds() {
    let db = helpers::test_db().await;
    let dev_id = Uuid::new_v4();
    let plan = plan_service::create_plan(&db, &dev_id, make_plan_req(9.99))
        .await
        .unwrap();

    let updated = plan_service::update_plan(
        &db,
        &dev_id,
        &plan.id,
        UpdatePlanRequest {
            name: Some("Renamed Plan".into()),
            tier: None,
            description: None,
            price: None,
            billing_cycle: None,
            service_access: None,
            is_active: None,
        },
    )
    .await
    .unwrap();

    assert_eq!(updated.name, "Renamed Plan");
    assert_eq!(updated.price, 9.99); // unchanged
}

#[tokio::test]
async fn test_update_plan_wrong_owner_returns_forbidden() {
    let db = helpers::test_db().await;
    let dev_a = Uuid::new_v4();
    let dev_b = Uuid::new_v4();

    let plan = plan_service::create_plan(&db, &dev_a, make_plan_req(9.99))
        .await
        .unwrap();

    let err = plan_service::update_plan(
        &db,
        &dev_b, // not the owner
        &plan.id,
        UpdatePlanRequest {
            name: Some("Hijack".into()),
            ..Default::default()
        },
    )
    .await
    .expect_err("should be forbidden");

    assert!(matches!(
        err,
        subscriptions::errors::ServiceError::Forbidden
    ));
}

#[tokio::test]
async fn test_update_plan_price_locked_with_active_subscriber() {
    let db = helpers::test_db().await;
    let dev_id = Uuid::new_v4();
    let client_id = Uuid::new_v4();

    let plan = plan_service::create_plan(&db, &dev_id, make_plan_req(9.99))
        .await
        .unwrap();

    // Manually insert an active subscription to trigger the lock.
    let sub_id = Uuid::new_v4().to_string();
    let plan_id_s = plan.id.to_string();
    let client_s = client_id.to_string();
    let start = chrono::Utc::now().to_rfc3339();
    let end = (chrono::Utc::now() + chrono::Duration::days(30)).to_rfc3339();
    sqlx::query!(
        "INSERT INTO subscriptions (id, client_id, plan_id, status, start_date, end_date)
         VALUES (?, ?, ?, 'active', ?, ?)",
        sub_id,
        client_s,
        plan_id_s,
        start,
        end
    )
    .execute(&db)
    .await
    .unwrap();

    let err = plan_service::update_plan(
        &db,
        &dev_id,
        &plan.id,
        UpdatePlanRequest {
            price: Some(19.99), // locked field
            ..Default::default()
        },
    )
    .await
    .expect_err("should reject price change with active subscribers");

    assert!(matches!(
        err,
        subscriptions::errors::ServiceError::LockedFields
    ));
}

// ─────────────────────────────────────────────
// delete_plan
// ─────────────────────────────────────────────

#[tokio::test]
async fn test_delete_plan_soft_deletes() {
    let db = helpers::test_db().await;
    let dev_id = Uuid::new_v4();
    let plan = plan_service::create_plan(&db, &dev_id, make_plan_req(9.99))
        .await
        .unwrap();

    plan_service::delete_plan(&db, &dev_id, &plan.id)
        .await
        .unwrap();

    // Plan should no longer appear in available_plans but should still exist.
    let available = plan_service::list_available_plans(&db).await.unwrap();
    assert!(!available.iter().any(|p| p.id == plan.id));
}

// ─────────────────────────────────────────────
// Default impl for UpdatePlanRequest (test convenience)
// ─────────────────────────────────────────────

impl Default for UpdatePlanRequest {
    fn default() -> Self {
        Self {
            name: None,
            tier: None,
            description: None,
            price: None,
            billing_cycle: None,
            service_access: None,
            is_active: None,
        }
    }
}
