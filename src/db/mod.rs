//! Database access layer.
//!
//! All SQL lives here.  The service layer calls these functions and never
//! touches `sqlx` directly, keeping the query surface easy to audit.
//!
//! ## N+1 elimination strategy
//!
//! The original Python service had several N+1 patterns:
//!
//! * `get_developer_plans` — one query per plan to count active subscriptions.
//! * `get_available_plans` — one query per plan to load `developer.name`.
//! * `get_client_subscriptions` — one query per subscription to load plan + developer.
//! * `get_developer_clients` — one query per client to load their subscriptions.
//! * `get_payment_history` — one query per payment to load plan name.
//!
//! All of these are replaced with single JOIN queries or aggregated subqueries.
//!
//! ## sqlx type-override annotations (`!`)
//!
//! SQLite's type system is dynamic, so sqlx conservatively infers many columns
//! as `Option<T>` even when the schema guarantees them non-null (e.g. columns
//! returned by `RETURNING`, computed `CASE` expressions, or `JOIN`ed columns
//! from NOT NULL columns on the right-hand table).  We use the `"col!: Type"`
//! syntax to assert non-nullability and map directly to the concrete Rust type,
//! avoiding `Option` wrappers throughout the row structs.

use chrono::{DateTime, Utc};
use sqlx::{Pool, Sqlite};
use uuid::Uuid;

use crate::errors::ServiceError;
use crate::models::{PaymentRow, PaymentStatus, PlanRow, SubscriptionRow, SubscriptionStatus};

// ─────────────────────────────────────────────
// Plans
// ─────────────────────────────────────────────

/// Insert a new subscription plan row.
pub async fn insert_plan(
    db: &Pool<Sqlite>,
    id: &Uuid,
    developer_id: &Uuid,
    name: &str,
    tier: &str,
    description: &str,
    price_cents: i64,
    billing_cycle: &str,
    service_access_json: &str,
) -> Result<PlanRow, ServiceError> {
    let id_s = id.to_string();
    let dev_s = developer_id.to_string();
    sqlx::query_as!(
        PlanRow,
        r#"
        INSERT INTO subscription_plans
            (id, developer_id, name, tier, description, price_cents, billing_cycle, service_access)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?)
        RETURNING
            id       as "id!: String",
            developer_id as "developer_id!: String",
            name     as "name!: String",
            tier     as "tier!: String",
            description as "description!: String",
            price_cents as "price_cents!: i64",
            billing_cycle as "billing_cycle!: String",
            service_access as "service_access!: String",
            is_active as "is_active!: bool",
            created_at as "created_at!: String",
            updated_at as "updated_at!: String"
        "#,
        id_s,
        dev_s,
        name,
        tier,
        description,
        price_cents,
        billing_cycle,
        service_access_json
    )
    .fetch_one(db)
    .await
    .map_err(ServiceError::Db)
}

/// Fetch a single plan by ID.
pub async fn get_plan_by_id(db: &Pool<Sqlite>, plan_id: &Uuid) -> Result<PlanRow, ServiceError> {
    let id_s = plan_id.to_string();
    sqlx::query_as!(
        PlanRow,
        r#"
        SELECT
            id       as "id!: String",
            developer_id as "developer_id!: String",
            name     as "name!: String",
            tier     as "tier!: String",
            description as "description!: String",
            price_cents as "price_cents!: i64",
            billing_cycle as "billing_cycle!: String",
            service_access as "service_access!: String",
            is_active as "is_active!: bool",
            created_at as "created_at!: String",
            updated_at as "updated_at!: String"
        FROM subscription_plans
        WHERE id = ?
        "#,
        id_s
    )
    .fetch_optional(db)
    .await
    .map_err(ServiceError::Db)?
    .ok_or(ServiceError::PlanNotFound)
}

/// Fetch all plans owned by a developer, each annotated with its active
/// subscriber count — done in a **single query** using a correlated subquery.
pub async fn get_plans_for_developer(
    db: &Pool<Sqlite>,
    developer_id: &Uuid,
) -> Result<Vec<(PlanRow, i64)>, ServiceError> {
    let dev_s = developer_id.to_string();
    let now = Utc::now().to_rfc3339();

    struct PlanWithCount {
        id: String,
        developer_id: String,
        name: String,
        tier: String,
        description: String,
        price_cents: i64,
        billing_cycle: String,
        service_access: String,
        is_active: bool,
        created_at: String,
        updated_at: String,
        active_subscriptions: i64,
    }

    let rows = sqlx::query_as!(
        PlanWithCount,
        r#"
        SELECT
            p.id           as "id!: String",
            p.developer_id as "developer_id!: String",
            p.name         as "name!: String",
            p.tier         as "tier!: String",
            p.description  as "description!: String",
            p.price_cents  as "price_cents!: i64",
            p.billing_cycle as "billing_cycle!: String",
            p.service_access as "service_access!: String",
            p.is_active    as "is_active!: bool",
            p.created_at   as "created_at!: String",
            p.updated_at   as "updated_at!: String",
            COALESCE((
                SELECT COUNT(*)
                FROM subscriptions s
                WHERE s.plan_id = p.id
                  AND s.status  = 'active'
                  AND s.end_date > ?
            ), 0) AS "active_subscriptions!: i64"
        FROM subscription_plans p
        WHERE p.developer_id = ?
        ORDER BY p.created_at DESC
        "#,
        now,
        dev_s
    )
    .fetch_all(db)
    .await
    .map_err(ServiceError::Db)?;

    Ok(rows
        .into_iter()
        .map(|r| {
            (
                PlanRow {
                    id: r.id,
                    developer_id: r.developer_id,
                    name: r.name,
                    tier: r.tier,
                    description: r.description,
                    price_cents: r.price_cents,
                    billing_cycle: r.billing_cycle,
                    service_access: r.service_access,
                    is_active: r.is_active,
                    created_at: r.created_at,
                    updated_at: r.updated_at,
                },
                r.active_subscriptions,
            )
        })
        .collect())
}

/// Fetch all active plans for client browsing — no N+1.
pub async fn get_active_plans(db: &Pool<Sqlite>) -> Result<Vec<PlanRow>, ServiceError> {
    sqlx::query_as!(
        PlanRow,
        r#"
        SELECT
            id           as "id!: String",
            developer_id as "developer_id!: String",
            name         as "name!: String",
            tier         as "tier!: String",
            description  as "description!: String",
            price_cents  as "price_cents!: i64",
            billing_cycle as "billing_cycle!: String",
            service_access as "service_access!: String",
            is_active    as "is_active!: bool",
            created_at   as "created_at!: String",
            updated_at   as "updated_at!: String"
        FROM subscription_plans
        WHERE is_active = 1
        ORDER BY created_at DESC
        "#
    )
    .fetch_all(db)
    .await
    .map_err(ServiceError::Db)
}

/// Update mutable plan fields.  Only non-`None` fields are written.
/// The caller is responsible for enforcing locked-field rules before calling
/// this function.
pub async fn update_plan(
    db: &Pool<Sqlite>,
    plan_id: &Uuid,
    name: Option<&str>,
    tier: Option<&str>,
    description: Option<&str>,
    price_cents: Option<i64>,
    billing_cycle: Option<&str>,
    service_access_json: Option<&str>,
    is_active: Option<bool>,
) -> Result<PlanRow, ServiceError> {
    // Load current row, apply updates, write back as a full UPDATE.
    let current = get_plan_by_id(db, plan_id).await?;
    let id_s = plan_id.to_string();
    let now = Utc::now().to_rfc3339();

    let new_name   = name.unwrap_or(&current.name);
    let new_tier   = tier.unwrap_or(&current.tier);
    let new_desc   = description.unwrap_or(&current.description);
    let new_price  = price_cents.unwrap_or(current.price_cents);
    let new_cycle  = billing_cycle.unwrap_or(&current.billing_cycle);
    let new_access = service_access_json.unwrap_or(&current.service_access);
    let new_active = is_active.unwrap_or(current.is_active);

    sqlx::query_as!(
        PlanRow,
        r#"
        UPDATE subscription_plans
        SET name           = ?,
            tier           = ?,
            description    = ?,
            price_cents    = ?,
            billing_cycle  = ?,
            service_access = ?,
            is_active      = ?,
            updated_at     = ?
        WHERE id = ?
        RETURNING
            id           as "id!: String",
            developer_id as "developer_id!: String",
            name         as "name!: String",
            tier         as "tier!: String",
            description  as "description!: String",
            price_cents  as "price_cents!: i64",
            billing_cycle as "billing_cycle!: String",
            service_access as "service_access!: String",
            is_active    as "is_active!: bool",
            created_at   as "created_at!: String",
            updated_at   as "updated_at!: String"
        "#,
        new_name,
        new_tier,
        new_desc,
        new_price,
        new_cycle,
        new_access,
        new_active,
        now,
        id_s
    )
    .fetch_one(db)
    .await
    .map_err(ServiceError::Db)
}

/// Soft-delete (deactivate) a plan.
pub async fn deactivate_plan(db: &Pool<Sqlite>, plan_id: &Uuid) -> Result<(), ServiceError> {
    let id_s = plan_id.to_string();
    let now = Utc::now().to_rfc3339();
    sqlx::query!(
        "UPDATE subscription_plans SET is_active = 0, updated_at = ? WHERE id = ?",
        now,
        id_s
    )
    .execute(db)
    .await
    .map_err(ServiceError::Db)?;
    Ok(())
}

/// Count active subscriptions on a plan (used for locked-field checks).
pub async fn count_active_subs_for_plan(
    db: &Pool<Sqlite>,
    plan_id: &Uuid,
) -> Result<i64, ServiceError> {
    let id_s = plan_id.to_string();
    let now = Utc::now().to_rfc3339();
    let count = sqlx::query_scalar!(
        r#"SELECT COUNT(*) as "count!: i64" FROM subscriptions
           WHERE plan_id = ? AND status = 'active' AND end_date > ?"#,
        id_s,
        now
    )
    .fetch_one(db)
    .await
    .map_err(ServiceError::Db)?;
    Ok(count)
}

// ─────────────────────────────────────────────
// Subscriptions
// ─────────────────────────────────────────────

/// Insert a new subscription row with status `pending`.
pub async fn insert_subscription(
    db: &Pool<Sqlite>,
    id: &Uuid,
    client_id: &Uuid,
    plan_id: &Uuid,
    start_date: &DateTime<Utc>,
    end_date: &DateTime<Utc>,
) -> Result<SubscriptionRow, ServiceError> {
    let id_s     = id.to_string();
    let client_s = client_id.to_string();
    let plan_s   = plan_id.to_string();
    let start_s  = start_date.to_rfc3339();
    let end_s    = end_date.to_rfc3339();
    sqlx::query_as!(
        SubscriptionRow,
        r#"
        INSERT INTO subscriptions (id, client_id, plan_id, status, start_date, end_date)
        VALUES (?, ?, ?, 'pending', ?, ?)
        RETURNING
            id         as "id!: String",
            client_id  as "client_id!: String",
            plan_id    as "plan_id!: String",
            status     as "status!: String",
            start_date as "start_date!: String",
            end_date   as "end_date!: String",
            created_at as "created_at!: String",
            updated_at as "updated_at!: String"
        "#,
        id_s,
        client_s,
        plan_s,
        start_s,
        end_s
    )
    .fetch_one(db)
    .await
    .map_err(ServiceError::Db)
}

/// Fetch a subscription row by ID.
pub async fn get_subscription_by_id(
    db: &Pool<Sqlite>,
    sub_id: &Uuid,
) -> Result<SubscriptionRow, ServiceError> {
    let id_s = sub_id.to_string();
    sqlx::query_as!(
        SubscriptionRow,
        r#"
        SELECT
            id         as "id!: String",
            client_id  as "client_id!: String",
            plan_id    as "plan_id!: String",
            status     as "status!: String",
            start_date as "start_date!: String",
            end_date   as "end_date!: String",
            created_at as "created_at!: String",
            updated_at as "updated_at!: String"
        FROM subscriptions WHERE id = ?
        "#,
        id_s
    )
    .fetch_optional(db)
    .await
    .map_err(ServiceError::Db)?
    .ok_or(ServiceError::SubscriptionNotFound)
}

/// Check whether a client already has an active subscription to a plan.
pub async fn has_active_subscription(
    db: &Pool<Sqlite>,
    client_id: &Uuid,
    plan_id: &Uuid,
) -> Result<bool, ServiceError> {
    let client_s = client_id.to_string();
    let plan_s   = plan_id.to_string();
    let now      = Utc::now().to_rfc3339();
    let count = sqlx::query_scalar!(
        r#"SELECT COUNT(*) as "count!: i64" FROM subscriptions
           WHERE client_id = ? AND plan_id = ? AND status = 'active' AND end_date > ?"#,
        client_s,
        plan_s,
        now
    )
    .fetch_one(db)
    .await
    .map_err(ServiceError::Db)?;
    Ok(count > 0)
}

/// Transition a subscription's status.
pub async fn update_subscription_status(
    db: &Pool<Sqlite>,
    sub_id: &Uuid,
    status: SubscriptionStatus,
) -> Result<(), ServiceError> {
    let id_s     = sub_id.to_string();
    let now      = Utc::now().to_rfc3339();
    let status_s = format!("{:?}", status).to_lowercase();
    let rows = sqlx::query!(
        "UPDATE subscriptions SET status = ?, updated_at = ? WHERE id = ?",
        status_s,
        now,
        id_s
    )
    .execute(db)
    .await
    .map_err(ServiceError::Db)?
    .rows_affected();

    if rows == 0 {
        return Err(ServiceError::SubscriptionNotFound);
    }
    Ok(())
}

/// Fetch all subscriptions for a client, JOINing plan and developer data so
/// that one query is sufficient.
pub async fn get_subscriptions_for_client(
    db: &Pool<Sqlite>,
    client_id: &Uuid,
) -> Result<Vec<ClientSubRow>, ServiceError> {
    let client_s = client_id.to_string();
    let now      = Utc::now().to_rfc3339();
    sqlx::query_as!(
        ClientSubRow,
        r#"
        SELECT
            s.id            as "id!: String",
            s.client_id     as "client_id!: String",
            s.plan_id       as "plan_id!: String",
            p.name          as "plan_name!: String",
            p.developer_id  as "developer_id!: String",
            s.status        as "status!: String",
            s.start_date    as "start_date!: String",
            s.end_date      as "end_date!: String",
            p.price_cents   as "price_cents!: i64",
            p.billing_cycle as "billing_cycle!: String",
            CAST(CASE
                WHEN s.status = 'active' AND s.end_date > ? THEN 1
                ELSE 0
            END AS INTEGER) as "is_active!: bool"
        FROM subscriptions s
        JOIN subscription_plans p ON p.id = s.plan_id
        WHERE s.client_id = ?
        ORDER BY s.created_at DESC
        "#,
        now,
        client_s
    )
    .fetch_all(db)
    .await
    .map_err(ServiceError::Db)
}

/// Flat row shape used by the JOIN query in `get_subscriptions_for_client`.
#[derive(sqlx::FromRow)]
pub struct ClientSubRow {
    pub id: String,
    pub client_id: String,
    pub plan_id: String,
    pub plan_name: String,
    pub developer_id: String,
    pub status: String,
    pub start_date: String,
    pub end_date: String,
    pub price_cents: i64,
    pub billing_cycle: String,
    pub is_active: bool,
}

/// Fetch all clients subscribed to any of a developer's plans, together with
/// their per-subscription details — single JOIN query, no N+1.
pub async fn get_clients_for_developer(
    db: &Pool<Sqlite>,
    developer_id: &Uuid,
) -> Result<Vec<DevClientRow>, ServiceError> {
    let dev_s = developer_id.to_string();
    sqlx::query_as!(
        DevClientRow,
        r#"
        SELECT
            s.client_id  as "client_id!: String",
            p.name       as "plan_name!: String",
            s.status     as "status!: String",
            s.start_date as "start_date!: String",
            s.end_date   as "end_date!: String",
            p.price_cents as "price_cents!: i64"
        FROM subscriptions s
        JOIN subscription_plans p ON p.id = s.plan_id
        WHERE p.developer_id = ?
        ORDER BY s.client_id, s.created_at DESC
        "#,
        dev_s
    )
    .fetch_all(db)
    .await
    .map_err(ServiceError::Db)
}

/// One row returned from the developer-clients JOIN query.
#[derive(sqlx::FromRow)]
pub struct DevClientRow {
    pub client_id: String,
    pub plan_name: String,
    pub status: String,
    pub start_date: String,
    pub end_date: String,
    pub price_cents: i64,
}

// ─────────────────────────────────────────────
// Payments
// ─────────────────────────────────────────────

/// Insert a new payment row in `pending` state.
pub async fn insert_payment(
    db: &Pool<Sqlite>,
    id: &Uuid,
    client_id: &Uuid,
    subscription_id: &Uuid,
    amount_cents: i64,
) -> Result<PaymentRow, ServiceError> {
    let id_s     = id.to_string();
    let client_s = client_id.to_string();
    let sub_s    = subscription_id.to_string();
    sqlx::query_as!(
        PaymentRow,
        r#"
        INSERT INTO payments (id, client_id, subscription_id, amount_cents, status)
        VALUES (?, ?, ?, ?, 'pending')
        RETURNING
            id              as "id!: String",
            client_id       as "client_id!: String",
            subscription_id as "subscription_id!: String",
            amount_cents    as "amount_cents!: i64",
            status          as "status!: String",
            external_ref    as "external_ref: String",
            created_at      as "created_at!: String",
            updated_at      as "updated_at!: String"
        "#,
        id_s,
        client_s,
        sub_s,
        amount_cents
    )
    .fetch_one(db)
    .await
    .map_err(ServiceError::Db)
}

/// Update a payment after the payment service returns its result.
pub async fn update_payment_status(
    db: &Pool<Sqlite>,
    payment_id: &Uuid,
    status: PaymentStatus,
    external_ref: Option<&str>,
) -> Result<(), ServiceError> {
    let id_s     = payment_id.to_string();
    let now      = Utc::now().to_rfc3339();
    let status_s = format!("{:?}", status).to_lowercase();
    sqlx::query!(
        "UPDATE payments SET status = ?, external_ref = ?, updated_at = ? WHERE id = ?",
        status_s,
        external_ref,
        now,
        id_s
    )
    .execute(db)
    .await
    .map_err(ServiceError::Db)?;
    Ok(())
}

/// Fetch payment history for a client, JOINing plan name — no N+1.
pub async fn get_payments_for_client(
    db: &Pool<Sqlite>,
    client_id: &Uuid,
) -> Result<Vec<PaymentWithPlan>, ServiceError> {
    let client_s = client_id.to_string();
    sqlx::query_as!(
        PaymentWithPlan,
        r#"
        SELECT
            pay.id              as "id!: String",
            pay.subscription_id as "subscription_id!: String",
            p.name              as "plan_name!: String",
            pay.amount_cents    as "amount_cents!: i64",
            pay.status          as "status!: String",
            pay.created_at      as "created_at!: String"
        FROM payments pay
        JOIN subscriptions s    ON s.id   = pay.subscription_id
        JOIN subscription_plans p ON p.id = s.plan_id
        WHERE pay.client_id = ?
        ORDER BY pay.created_at DESC
        "#,
        client_s
    )
    .fetch_all(db)
    .await
    .map_err(ServiceError::Db)
}

/// Flat row shape used by the payment history JOIN query.
#[derive(sqlx::FromRow)]
pub struct PaymentWithPlan {
    pub id: String,
    pub subscription_id: String,
    pub plan_name: String,
    pub amount_cents: i64,
    pub status: String,
    pub created_at: String,
}

// ─────────────────────────────────────────────
// Analytics
// ─────────────────────────────────────────────

/// Aggregated analytics figures for a developer — single query.
pub async fn get_developer_analytics_raw(
    db: &Pool<Sqlite>,
    developer_id: &Uuid,
) -> Result<AnalyticsRaw, ServiceError> {
    let dev_s = developer_id.to_string();
    let now   = Utc::now().to_rfc3339();
    sqlx::query_as!(
        AnalyticsRaw,
        r#"
        SELECT
            COUNT(DISTINCT p.id) AS "total_plans!: i64",
            COUNT(s.id)          AS "total_subscriptions!: i64",
            COALESCE(SUM(CASE WHEN s.status = 'active' AND s.end_date > ? THEN 1 ELSE 0 END), 0)
                                 AS "active_subscriptions!: i64",
            COALESCE(SUM(CASE WHEN pay.status = 'success' THEN pay.amount_cents ELSE 0 END), 0)
                                 AS "total_revenue_cents!: i64"
        FROM subscription_plans p
        LEFT JOIN subscriptions  s   ON s.plan_id          = p.id
        LEFT JOIN payments       pay ON pay.subscription_id = s.id
        WHERE p.developer_id = ?
        "#,
        now,
        dev_s
    )
    .fetch_one(db)
    .await
    .map_err(ServiceError::Db)
}

/// Raw aggregate row from developer analytics query.
#[derive(sqlx::FromRow)]
pub struct AnalyticsRaw {
    pub total_plans: i64,
    pub total_subscriptions: i64,
    pub active_subscriptions: i64,
    pub total_revenue_cents: i64,
}

/// Monthly revenue for the last N months — one row per month.
pub async fn get_monthly_revenue(
    db: &Pool<Sqlite>,
    developer_id: &Uuid,
    months: u32,
) -> Result<Vec<MonthRevRow>, ServiceError> {
    let dev_s = developer_id.to_string();
    let mut rows = Vec::new();
    let now = Utc::now();

    for i in (0..months).rev() {
        let month_start = chrono::NaiveDate::from_ymd_opt(
            now.format("%Y").to_string().parse::<i32>().unwrap_or(2024),
            now.format("%m").to_string().parse::<u32>().unwrap_or(1),
            1,
        )
        .unwrap_or_default();

        let target  = subtract_months(month_start, i);
        let start_s = format!("{}-{:02}-01T00:00:00Z", target.year, target.month);
        let next    = if target.month == 12 {
            format!("{}-01-01T00:00:00Z", target.year + 1)
        } else {
            format!("{}-{:02}-01T00:00:00Z", target.year, target.month + 1)
        };
        let label = format!("{}-{:02}", target.year, target.month);

        let amount: i64 = sqlx::query_scalar!(
            r#"
            SELECT COALESCE(SUM(pay.amount_cents), 0) as "total!: i64"
            FROM payments pay
            JOIN subscriptions s    ON s.id   = pay.subscription_id
            JOIN subscription_plans p ON p.id = s.plan_id
            WHERE p.developer_id = ?
              AND pay.status     = 'success'
              AND pay.created_at >= ?
              AND pay.created_at <  ?
            "#,
            dev_s,
            start_s,
            next
        )
        .fetch_one(db)
        .await
        .map_err(ServiceError::Db)?;

        rows.push(MonthRevRow { month: label, revenue_cents: amount });
    }
    Ok(rows)
}

struct YearMonth { year: i32, month: u32 }

fn subtract_months(base: chrono::NaiveDate, months: u32) -> YearMonth {
    let mut year  = base.format("%Y").to_string().parse::<i32>().unwrap_or(2024);
    let mut month = base.format("%m").to_string().parse::<u32>().unwrap_or(1);
    for _ in 0..months {
        if month == 1 { month = 12; year -= 1; } else { month -= 1; }
    }
    YearMonth { year, month }
}

pub struct MonthRevRow {
    pub month: String,
    pub revenue_cents: i64,
}

// ─────────────────────────────────────────────
// Audit log
// ─────────────────────────────────────────────

/// Append an audit log entry.
pub async fn insert_audit_log(
    db: &Pool<Sqlite>,
    user_id: Option<&Uuid>,
    action: &str,
    details: &str,
    ip_address: &str,
) -> Result<(), ServiceError> {
    let id     = Uuid::new_v4().to_string();
    let user_s = user_id.map(|u| u.to_string());
    sqlx::query!(
        "INSERT INTO audit_logs (id, user_id, action, details, ip_address) VALUES (?, ?, ?, ?, ?)",
        id, user_s, action, details, ip_address
    )
    .execute(db)
    .await
    .map_err(ServiceError::Db)?;
    Ok(())
}
