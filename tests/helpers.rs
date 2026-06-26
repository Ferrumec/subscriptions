//! Shared test helpers.
//!
//! Each test gets a fresh in-memory SQLite database so tests are fully
//! isolated and can run in parallel without file-system conflicts.

use sqlx::{sqlite::SqlitePoolOptions, Pool, Sqlite};

/// Create an isolated in-memory SQLite pool and apply all migrations.
pub async fn test_db() -> Pool<Sqlite> {
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        // `?mode=memory&cache=shared` with a unique name gives each call its
        // own isolated database while still running in-process.
        .connect("sqlite::memory:")
        .await
        .expect("failed to open in-memory SQLite");

    sqlx::migrate!("./migrations")
        .run(&pool)
        .await
        .expect("migration failed");

    pool
}
