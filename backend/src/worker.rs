//! Worker nền: xử lý snapshot `pending` (đánh thức bằng NOTIFY hoặc mỗi 5 s) và chạy việc định kỳ.
use crate::groups::{self, SnapshotRow};
use crate::metrics::{self, Loop};
use sqlx::postgres::PgListener;
use sqlx::PgPool;
use std::time::{Duration, Instant};

pub const CHANNEL: &str = "snapshots";
const POLL: Duration = Duration::from_secs(5);
const SWEEP_EVERY: Duration = Duration::from_secs(30);

pub fn spawn(pool: PgPool) {
    tokio::spawn(async move {
        let started = Instant::now();
        loop {
            if let Err(error) = run(&pool, started).await {
                tracing::error!(error = format!("{error:#}"), "worker dừng, chạy lại sau 5 s");
                tokio::time::sleep(POLL).await;
            }
        }
    });
}

async fn run(pool: &PgPool, started: Instant) -> anyhow::Result<()> {
    let mut listener = PgListener::connect_with(pool).await?;
    listener.listen(CHANNEL).await?;
    let mut last_sweep: Option<Instant> = None;

    loop {
        metrics::beat(Loop::Worker);
        while process_next(pool).await? {
            metrics::beat(Loop::Worker);
        }

        if last_sweep.is_none_or(|t| t.elapsed() >= SWEEP_EVERY) {
            groups::sweep(pool, started).await?;
            last_sweep = Some(Instant::now());
        }

        if let Ok(Err(error)) = tokio::time::timeout(POLL, listener.recv()).await {
            return Err(error.into());
        }
    }
}

/// Xử lý snapshot `pending` cũ nhất. Trả `false` khi không còn gì.
pub async fn process_next(pool: &PgPool) -> anyhow::Result<bool> {
    let mut tx = pool.begin().await?;
    groups::lock(&mut tx).await?;
    let Some(snap): Option<SnapshotRow> = sqlx::query_as(
        "SELECT id, integration_id, body FROM snapshots WHERE status = 'pending' ORDER BY id LIMIT 1 FOR UPDATE SKIP LOCKED",
    )
    .fetch_optional(&mut *tx)
    .await?
    else {
        tx.commit().await?;
        return Ok(false);
    };

    // Savepoint: snapshot lỗi chỉ bị đánh dấu failed, không chặn snapshot sau.
    let mut inner = sqlx::Connection::begin(&mut *tx).await?;
    // Đếm cho /metrics sau khi commit: commit lỗi thì snapshot còn pending, sẽ được xử lý lại.
    let failed = match groups::process_snapshot(&mut inner, &snap).await {
        Ok(outcome) => {
            inner.commit().await?;
            sqlx::query("UPDATE snapshots SET status = 'processed', error = NULL, processed_at = now() WHERE id = $1")
                .bind(snap.id)
                .execute(&mut *tx)
                .await?;
            tracing::debug!(snapshot = snap.id, ?outcome, "snapshot processed");
            false
        }
        Err(error) => {
            inner.rollback().await?;
            let message = format!("{error:#}");
            tracing::warn!(snapshot = snap.id, error = %message, "snapshot failed");
            sqlx::query("UPDATE snapshots SET status = 'failed', error = $2, processed_at = now() WHERE id = $1")
                .bind(snap.id)
                .bind(message)
                .execute(&mut *tx)
                .await?;
            true
        }
    };
    tx.commit().await?;
    metrics::snapshot_done(failed);
    Ok(true)
}
