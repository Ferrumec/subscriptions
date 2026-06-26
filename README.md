# subscriptions

Subscription management microservice for the Ferrumec ecosystem, rewritten in Rust.

## Stack

| Concern | Crate |
|---|---|
| Web framework | `actix-web 4` |
| Auth / JWT | `actixutils` (Ferrumec internal) |
| Database | `sqlx 0.8` + SQLite |
| Event bus | `tokio::sync::broadcast` (swap for `typed-eventbus` or NATS) |
| Logging | `tracing` + `tracing-actix-web` |

---

## Architecture

```
handlers/
  developer.rs   POST/GET/PATCH/DELETE /developer/...
  client.rs      GET/POST/DELETE       /client/...

services/
  plan_service.rs          Create, list, update (locked-field rules), soft-delete
  subscription_service.rs  Subscribe, cancel, list, handle payment results
  analytics_service.rs     Aggregated stats + payment history

db/mod.rs        All SQL — JOIN-based, no N+1 queries

events.rs        EventBus trait + InProcessBus implementation

models/mod.rs    Domain types, DB row types, request/response shapes
errors/mod.rs    ServiceError with ResponseError impl
```

---

## Payment flow

```
Client → POST /client/subscribe
  → creates pending subscription + pending payment row
  → emits DebitRequest onto event bus

Payment service receives DebitRequest
  → processes Stripe / internal debit
  → emits DebitResult onto event bus

Background listener (spawn_debit_result_listener)
  → receives DebitResult
  → on success: subscription → active,  payment → success
  → on failure: subscription → cancelled, payment → failed
```

---

## API

### Developer routes (require `Authority` JWT)

| Method | Path | Description |
|---|---|---|
| `POST` | `/developer/plans` | Create a plan |
| `GET` | `/developer/plans` | List own plans with subscriber counts |
| `PATCH` | `/developer/plans/:id` | Update a plan (price/cycle locked if active subscribers exist) |
| `DELETE` | `/developer/plans/:id` | Soft-delete a plan |
| `GET` | `/developer/analytics` | Revenue and subscription stats |
| `GET` | `/developer/clients` | All clients, grouped, with their subscriptions |

### Client routes (require `Identity` JWT)

| Method | Path | Description |
|---|---|---|
| `GET` | `/client/plans` | Browse all active plans |
| `POST` | `/client/subscribe` | Subscribe to a plan |
| `GET` | `/client/subscriptions` | List own subscriptions |
| `DELETE` | `/client/subscriptions/:id` | Cancel a subscription |
| `GET` | `/client/payments` | Payment history |

---

## Configuration

| Variable | Default | Description |
|---|---|---|
| `DATABASE_URL` | `sqlite://subscriptions.db` | SQLite file path |
| `BIND_ADDR` | `0.0.0.0:8080` | HTTP listen address |
| `RUST_LOG` | `info` | Log filter (e.g. `debug,sqlx=warn`) |

---

## Running

```bash
# Development
cargo run

# With custom settings
DATABASE_URL=sqlite://dev.db RUST_LOG=debug cargo run

# Tests (fully in-memory, no file I/O)
cargo test
```

---

## N+1 elimination

The original Python service made N extra queries for every item in several list
endpoints.  All have been replaced with single JOIN or aggregated subqueries:

| Endpoint | Original | Rewrite |
|---|---|---|
| `GET /developer/plans` | 1 + N queries (count per plan) | 1 query with correlated subquery |
| `GET /client/plans` | 1 + N queries (developer name per plan) | 1 query |
| `GET /client/subscriptions` | 1 + N queries (plan+developer per sub) | 1 JOIN query |
| `GET /developer/clients` | 1 + N queries (subs per client) | 1 JOIN query, grouped in Rust |
| `GET /client/payments` | 1 + N queries (plan name per payment) | 1 JOIN query |

---

## Update / delete plan rules

- **`name`, `description`, `tier`, `service_access`, `is_active`** — freely updatable.
- **`price`, `billing_cycle`** — locked when the plan has ≥ 1 active subscriber.
  Returns `409 Conflict` if a change is attempted.
- **Delete** — soft-delete only (`is_active = false`).  Existing subscriptions
  are preserved; the plan simply disappears from the client browsing list.
