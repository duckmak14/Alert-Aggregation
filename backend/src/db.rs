use anyhow::{Context, Result};
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;
use std::time::Duration;
use uuid::Uuid;

pub async fn connect(url: &str) -> Result<PgPool> {
    PgPoolOptions::new()
        .max_connections(10)
        .acquire_timeout(Duration::from_secs(10))
        .connect(url)
        .await
        .context("kết nối Postgres")
}

/// Tạo tài khoản Admin đầu tiên (Admin:Email / Admin:Password) khi chưa có người dùng nào.
pub async fn seed_admin(pool: &PgPool, email: Option<&str>, password: Option<&str>) -> Result<()> {
    let (Some(email), Some(password)) = (email, password) else {
        return Ok(());
    };

    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users")
        .fetch_one(pool)
        .await?;
    if count > 0 {
        return Ok(());
    }

    let hash = bcrypt::hash(password, bcrypt::DEFAULT_COST)?;
    sqlx::query(
        "INSERT INTO users (id, email, display_name, password_hash, roles) VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(Uuid::new_v4())
    .bind(email.trim().to_lowercase())
    .bind("Administrator")
    .bind(hash)
    .bind(vec!["Admin".to_owned()])
    .execute(pool)
    .await?;

    tracing::info!(email, "đã tạo tài khoản Admin đầu tiên");
    Ok(())
}
