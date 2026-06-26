//! Domain models.
//!
//! Each `Row` struct maps 1-to-1 to a database table row and is used only
//! inside the `db` layer.  Public-facing types (request/response bodies) live
//! in the same file and are kept separate from the persistence layer so that
//! schema changes don't force API changes and vice-versa.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use uuid::Uuid;

// ─────────────────────────────────────────────
// Enums
// ─────────────────────────────────────────────

/// Allowed values for `subscription_plans.tier`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(type_name = "TEXT", rename_all = "lowercase")]
pub enum Tier {
    Basic,
    Pro,
    Premium,
}

/// Allowed values for `subscription_plans.billing_cycle`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(type_name = "TEXT", rename_all = "lowercase")]
pub enum BillingCycle {
    Monthly,
    Yearly,
}

/// Allowed values for `subscriptions.status`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(type_name = "TEXT", rename_all = "lowercase")]
pub enum SubscriptionStatus {
    Pending,
    Active,
    Expired,
    Cancelled,
}

/// Allowed values for `payments.status`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(type_name = "TEXT", rename_all = "lowercase")]
pub enum PaymentStatus {
    Pending,
    Success,
    Failed,
}

// ─────────────────────────────────────────────
// DB row types (internal)
// ─────────────────────────────────────────────

/// Raw row from `subscription_plans`.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct PlanRow {
    pub id: String,
    pub developer_id: String,
    pub name: String,
    pub tier: String,
    pub description: String,
    /// Price in cents (e.g. 999 = $9.99).
    pub price_cents: i64,
    pub billing_cycle: String,
    /// JSON-encoded `HashMap<String, bool>`.
    pub service_access: String,
    pub is_active: bool,
    pub created_at: String,
    pub updated_at: String,
}

/// Raw row from `subscriptions`.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct SubscriptionRow {
    pub id: String,
    pub client_id: String,
    pub plan_id: String,
    pub status: String,
    pub start_date: String,
    pub end_date: String,
    pub created_at: String,
    pub updated_at: String,
}

/// Raw row from `payments`.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct PaymentRow {
    pub id: String,
    pub client_id: String,
    pub subscription_id: String,
    pub amount_cents: i64,
    pub status: String,
    pub external_ref: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

// ─────────────────────────────────────────────
// Request bodies
// ─────────────────────────────────────────────

/// POST /developer/plans — create a new subscription plan.
#[derive(Debug, Deserialize)]
pub struct CreatePlanRequest {
    pub name: String,
    pub tier: Tier,
    pub description: String,
    /// Price in dollars/cents as a float, e.g. `9.99`. Stored as integer cents.
    pub price: f64,
    pub billing_cycle: BillingCycle,
    /// Map of service name → whether this plan grants access.
    pub service_access: HashMap<String, bool>,
}

/// PATCH /developer/plans/:id — partial update.
///
/// Fields that are `None` are left unchanged.  `price` and `billing_cycle`
/// are rejected with `409 Conflict` when the plan has active subscribers.
#[derive(Debug, Deserialize)]
pub struct UpdatePlanRequest {
    pub name: Option<String>,
    pub tier: Option<Tier>,
    pub description: Option<String>,
    /// Changing price requires no active subscribers (see service layer).
    pub price: Option<f64>,
    /// Changing billing_cycle requires no active subscribers.
    pub billing_cycle: Option<BillingCycle>,
    pub service_access: Option<HashMap<String, bool>>,
    pub is_active: Option<bool>,
}

/// POST /client/subscribe — subscribe to a plan.
#[derive(Debug, Deserialize)]
pub struct SubscribeRequest {
    pub plan_id: Uuid,
}

// ─────────────────────────────────────────────
// Response bodies
// ─────────────────────────────────────────────

/// Public view of a subscription plan returned to API consumers.
#[derive(Debug, Serialize)]
pub struct PlanResponse {
    pub id: Uuid,
    pub developer_id: Uuid,
    pub name: String,
    pub tier: String,
    pub description: String,
    /// Price in dollars as a float for readability.
    pub price: f64,
    pub billing_cycle: String,
    pub service_access: HashMap<String, bool>,
    pub is_active: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Plan listing item that includes a live subscriber count (for developers).
#[derive(Debug, Serialize)]
pub struct PlanWithStats {
    #[serde(flatten)]
    pub plan: PlanResponse,
    pub active_subscriptions: i64,
}

/// Public view of a subscription.
#[derive(Debug, Serialize)]
pub struct SubscriptionResponse {
    pub id: Uuid,
    pub client_id: Uuid,
    pub plan_id: Uuid,
    pub plan_name: String,
    pub developer_id: Uuid,
    pub status: String,
    pub start_date: DateTime<Utc>,
    pub end_date: DateTime<Utc>,
    /// Price in dollars at time of subscription.
    pub price: f64,
    pub billing_cycle: String,
    pub is_active: bool,
}

/// Public view of a payment record.
#[derive(Debug, Serialize)]
pub struct PaymentResponse {
    pub id: Uuid,
    pub subscription_id: Uuid,
    pub plan_name: String,
    pub amount: f64,
    pub status: String,
    pub created_at: DateTime<Utc>,
}

/// Developer analytics overview.
#[derive(Debug, Serialize)]
pub struct AnalyticsResponse {
    pub total_plans: i64,
    pub total_subscriptions: i64,
    pub active_subscriptions: i64,
    pub total_revenue: f64,
    pub monthly_revenue: Vec<MonthlyRevenue>,
}

/// One month's revenue bucket.
#[derive(Debug, Serialize)]
pub struct MonthlyRevenue {
    /// `YYYY-MM` formatted string.
    pub month: String,
    pub revenue: f64,
}

/// Developer's client list entry.
#[derive(Debug, Serialize)]
pub struct ClientEntry {
    pub client_id: Uuid,
    pub subscriptions: Vec<ClientSubEntry>,
}

/// One subscription entry inside a `ClientEntry`.
#[derive(Debug, Serialize)]
pub struct ClientSubEntry {
    pub plan_name: String,
    pub status: String,
    pub start_date: DateTime<Utc>,
    pub end_date: DateTime<Utc>,
    pub amount: f64,
}

// ─────────────────────────────────────────────
// Event bus types
// ─────────────────────────────────────────────

/// Emitted when a new subscription needs payment.
/// The payment service listens for this and processes the debit.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DebitRequest {
    pub payment_id: Uuid,
    pub subscription_id: Uuid,
    pub client_id: Uuid,
    /// Amount in cents.
    pub amount_cents: i64,
}

/// Emitted by the payment service after processing a debit.
/// The subscriptions service listens for this to activate/fail the subscription.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DebitResult {
    pub payment_id: Uuid,
    pub subscription_id: Uuid,
    pub success: bool,
    /// Payment gateway reference (e.g. Stripe PaymentIntent ID).
    pub external_ref: Option<String>,
}

// ─────────────────────────────────────────────
// Helpers
// ─────────────────────────────────────────────

impl PlanRow {
    /// Parse `service_access` JSON into a typed map.
    pub fn parse_service_access(&self) -> HashMap<String, bool> {
        serde_json::from_str(&self.service_access).unwrap_or_default()
    }

    /// Convert a raw row into the public API response shape.
    pub fn into_response(self) -> PlanResponse {
        let price = self.price_cents as f64 / 100.0;
        let service_access = self.parse_service_access();
        PlanResponse {
            id: Uuid::parse_str(&self.id).unwrap_or_default(),
            developer_id: Uuid::parse_str(&self.developer_id).unwrap_or_default(),
            name: self.name,
            tier: self.tier,
            description: self.description,
            price,
            billing_cycle: self.billing_cycle,
            service_access,
            is_active: self.is_active,
            created_at: self.created_at.parse().unwrap_or_default(),
            updated_at: self.updated_at.parse().unwrap_or_default(),
        }
    }
}
