mod alerts;
mod auth;
mod sources;
mod webhook;

use crate::state::AppState;
use axum::extract::DefaultBodyLimit;
use axum::routing::{delete, get, post};
use axum::Router;
use tower::Layer;
use tower_http::catch_panic::CatchPanicLayer;
use tower_http::normalize_path::{NormalizePath, NormalizePathLayer};
use tower_http::trace::TraceLayer;

/// Toàn bộ HTTP API. Bỏ dấu "/" cuối đường dẫn trước khi định tuyến (frontend bật trailingSlash).
pub fn app(state: AppState) -> NormalizePath<Router> {
    let api = Router::new()
        .route("/auth/login", post(auth::login))
        .route("/auth/me", get(auth::me))
        .route("/webhook/alertmanager", post(webhook::receive))
        .route("/alerts", get(alerts::list))
        .route("/alerts/summary", get(alerts::summary))
        .route("/alerts/{id}", get(alerts::details))
        .route("/sources", get(sources::list).post(sources::create))
        .route("/sources/{id}", delete(sources::remove).patch(sources::update))
        .route("/sources/{id}/rotate-token", post(sources::rotate_token));

    let router = Router::new()
        .route("/healthz", get(|| async { "ok" }))
        .nest("/api", api)
        .layer(DefaultBodyLimit::max(10 * 1024 * 1024))
        .layer(TraceLayer::new_for_http())
        .layer(CatchPanicLayer::new())
        .with_state(state);

    NormalizePathLayer::trim_trailing_slash().layer(router)
}
