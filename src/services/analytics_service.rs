//! Analytics and payment history service.

use sqlx::{Pool, Sqlite};
use uuid::Uuid;

use crate::db;
use crate::errors::ServiceError;
use crate::models::{AnalyticsResponse, MonthlyRevenue, PaymentResponse};

/// Return aggregated analytics for a developer's plans and subscriptions.
pub async fn get_developer_analytics(
    db: &Pool<Sqlite>,
    developer_id: &Uuid,
) -> Result<AnalyticsResponse, ServiceError> {
    let raw = db::get_developer_analytics_raw(db, developer_id).await?;
    let monthly_rows = db::get_monthly_revenue(db, developer_id, 12).await?;

    Ok(AnalyticsResponse {
        total_plans: raw.total_plans,
        total_subscriptions: raw.total_subscriptions,
        active_subscriptions: raw.active_subscriptions,
        total_revenue: raw.total_revenue_cents as f64 / 100.0,
        monthly_revenue: monthly_rows
            .into_iter()
            .map(|r| MonthlyRevenue {
                month: r.month,
                revenue: r.revenue_cents as f64 / 100.0,
            })
            .collect(),
    })
}

/// Return the payment history for a client with plan names joined.
pub async fn get_payment_history(
    db: &Pool<Sqlite>,
    client_id: &Uuid,
) -> Result<Vec<PaymentResponse>, ServiceError> {
    let rows = db::get_payments_for_client(db, client_id).await?;
    Ok(rows
        .into_iter()
        .map(|r| PaymentResponse {
            id: r.id.parse().unwrap_or_default(),
            subscription_id: r.subscription_id.parse().unwrap_or_default(),
            plan_name: r.plan_name,
            amount: r.amount_cents as f64 / 100.0,
            status: r.status,
            created_at: r.created_at.parse().unwrap_or_default(),
        })
        .collect())
}
