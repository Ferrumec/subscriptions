-- subscriptions service schema
-- All timestamps are stored as TEXT in ISO-8601 UTC (SQLite has no native datetime type)

CREATE TABLE IF NOT EXISTS subscription_plans (
    id              TEXT    PRIMARY KEY,           -- UUID v4
    developer_id    TEXT    NOT NULL,              -- actixutils Authority.sub
    name            TEXT    NOT NULL,
    tier            TEXT    NOT NULL CHECK (tier IN ('basic', 'pro', 'premium')),
    description     TEXT    NOT NULL,
    -- Price stored as INTEGER cents to avoid floating-point rounding
    price_cents     INTEGER NOT NULL CHECK (price_cents > 0),
    billing_cycle   TEXT    NOT NULL CHECK (billing_cycle IN ('monthly', 'yearly')),
    -- JSON object mapping service names → bool
    service_access  TEXT    NOT NULL DEFAULT '{}',
    is_active       INTEGER NOT NULL DEFAULT 1,
    created_at      TEXT    NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at      TEXT    NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

CREATE TABLE IF NOT EXISTS subscriptions (
    id              TEXT    PRIMARY KEY,
    client_id       TEXT    NOT NULL,
    plan_id         TEXT    NOT NULL REFERENCES subscription_plans(id) ON DELETE CASCADE,
    status          TEXT    NOT NULL CHECK (status IN ('pending', 'active', 'expired', 'cancelled')),
    start_date      TEXT    NOT NULL,
    end_date        TEXT    NOT NULL,
    created_at      TEXT    NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at      TEXT    NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

CREATE INDEX IF NOT EXISTS idx_subscriptions_client   ON subscriptions(client_id);
CREATE INDEX IF NOT EXISTS idx_subscriptions_plan     ON subscriptions(plan_id);
CREATE INDEX IF NOT EXISTS idx_subscriptions_status   ON subscriptions(status);

CREATE TABLE IF NOT EXISTS payments (
    id              TEXT    PRIMARY KEY,
    client_id       TEXT    NOT NULL,
    subscription_id TEXT    NOT NULL REFERENCES subscriptions(id) ON DELETE CASCADE,
    -- Amount in cents, matches price_cents at time of payment
    amount_cents    INTEGER NOT NULL,
    status          TEXT    NOT NULL CHECK (status IN ('pending', 'success', 'failed')),
    -- Filled by the payment service via the event bus
    external_ref    TEXT,
    created_at      TEXT    NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at      TEXT    NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

CREATE INDEX IF NOT EXISTS idx_payments_client       ON payments(client_id);
CREATE INDEX IF NOT EXISTS idx_payments_subscription ON payments(subscription_id);

CREATE TABLE IF NOT EXISTS audit_logs (
    id          TEXT    PRIMARY KEY,
    user_id     TEXT,
    action      TEXT    NOT NULL,
    details     TEXT    NOT NULL,
    ip_address  TEXT    NOT NULL,
    created_at  TEXT    NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

CREATE INDEX IF NOT EXISTS idx_audit_user ON audit_logs(user_id);
