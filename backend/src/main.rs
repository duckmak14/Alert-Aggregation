//! alert-api: nạp cấu hình, kết nối Postgres, chạy migration, phục vụ HTTP.
mod alertmanager;
mod audit;
mod auth;
mod channels;
mod config;
mod db;
mod error;
mod escalation;
mod groups;
mod incidents;
mod matchers;
mod messenger;
mod metrics;
mod oncall;
mod routes;
mod silences;
mod state;
mod totp;
mod worker;

use anyhow::Context;
use axum::extract::Request;
use axum::ServiceExt;
use std::path::PathBuf;
use std::sync::Arc;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info,sqlx=warn")))
        .init();

    // sqlx kéo rustls với `ring`, reqwest kéo `aws-lc-rs`: chọn rõ một provider, nếu không rustls sẽ panic
    // khi dựng TLS vì không biết dùng cái nào.
    if rustls::crypto::aws_lc_rs::default_provider().install_default().is_err() {
        tracing::warn!("rustls CryptoProvider đã được cài từ trước");
    }

    // Thư mục chứa appsettings.json (mặc định thư mục hiện tại).
    let content_root = std::env::var_os("CONTENT_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let config = config::Config::load(&content_root)?;

    let pool = db::connect(&config.database_url).await?;
    if config.run_migrations {
        sqlx::migrate!("./migrations")
            .run(&pool)
            .await
            .context("chạy migration")?;
    }
    db::seed_admin(&pool, config.admin_email.as_deref(), config.admin_password.as_deref()).await?;

    worker::spawn(pool.clone());
    let silences = silences::Client::new()?;
    silences::spawn(pool.clone(), silences.clone());

    let telegram = match config.telegram.bot_token.as_deref() {
        Some(token) => Some(Arc::new(messenger::telegram::Telegram::new(
            &config.telegram.api_base,
            token,
        )?)),
        None => None,
    };
    match (&telegram, config.telegram.enabled) {
        (Some(client), true) => {
            messenger::dispatch::spawn(messenger::dispatch::Dispatcher {
                pool: pool.clone(),
                telegram: client.clone(),
                actions: config.telegram.actions,
            });
            tracing::info!("đã bật gửi Telegram");
        }
        _ => tracing::info!("gửi Telegram đang tắt (Telegram:Enabled=false)"),
    }
    match (&telegram, config.telegram.actions) {
        (Some(client), true) => {
            messenger::poll::spawn(messenger::poll::Poller {
                pool: pool.clone(),
                telegram: client.clone(),
            });
            if !config.telegram.enabled {
                tracing::warn!(
                    "Telegram:Actions bật nhưng Telegram:Enabled tắt: nhận thao tác, nhưng tin gốc không có nút"
                );
            }
        }
        _ => tracing::info!("nút thao tác Telegram đang tắt (Telegram:Actions=false)"),
    }

    // Gửi Email / Webhook: worker luôn chạy (không có việc thì nghỉ). Thiếu SMTP chỉ làm kênh email báo lỗi.
    let channels = Arc::new(config.channels.clone());
    channels::dispatch::spawn(channels::dispatch::Dispatcher {
        pool: pool.clone(),
        settings: channels.clone(),
        http: channels::send::http_client()?,
        limiter: channels::dispatch::Limiter::default(),
    });
    if channels.smtp.is_none() {
        tracing::info!("chưa cấu hình SMTP (Smtp:Host): kênh email sẽ báo lỗi khi gửi");
    }

    let state = state::AppState {
        pool,
        jwt: Arc::new(auth::Jwt::new(&config.jwt)),
        telegram,
        telegram_actions: config.telegram.actions,
        silences,
        channels,
    };

    let listener = tokio::net::TcpListener::bind(&config.address)
        .await
        .with_context(|| format!("binding {}", config.address))?;
    tracing::info!("Now listening on: http://{}", listener.local_addr()?);

    let app = routes::app(state);
    axum::serve(listener, ServiceExt::<Request>::into_make_service(app))
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        tokio::signal::ctrl_c().await.ok();
    };

    // Pod bị dừng (OpenShift gửi SIGTERM).
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut signal) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            signal.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
    tracing::info!("Application is shutting down...");
}
