mod alert_groups;
mod audit_log;
mod auth;
pub mod channels;
pub mod destinations;
mod escalation;
pub(crate) mod incidents;
mod integrations;
mod oncall;
mod postmortems;
mod routing;
mod silences;
mod snapshots;
mod tokens;
mod totp;
mod users;
mod webhook;

use crate::state::AppState;
use axum::extract::DefaultBodyLimit;
use axum::routing::{delete, get, patch, post};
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
        .route("/me/password", post(auth::change_password))
        .route(
            "/me/telegram-link",
            post(auth::create_telegram_link).delete(auth::delete_telegram_link),
        )
        .route("/me/tokens", get(tokens::list).post(tokens::create))
        .route("/me/tokens/{id}", delete(tokens::revoke))
        .route("/users", get(users::list).post(users::create))
        .route("/users/options", get(users::options))
        .route("/users/{id}", patch(users::update))
        .route("/users/{id}/reset-password", post(users::reset_password))
        .route("/users/{id}/reset-totp", post(users::reset_totp))
        .route("/me/totp/setup", post(totp::setup))
        .route("/me/totp/enable", post(totp::enable))
        .route("/me/totp/disable", post(totp::disable))
        .route("/me/totp/recovery-codes", post(totp::regenerate_recovery_codes))
        .route("/webhook/alertmanager", post(webhook::receive))
        .route("/alert-groups", get(alert_groups::list))
        .route("/alert-groups/summary", get(alert_groups::summary))
        .route("/alert-groups/{id}", get(alert_groups::details))
        .route("/alert-groups/{id}/deliveries", get(channels::group_deliveries))
        .route("/alert-groups/{id}/silence", post(silences::silence))
        .route("/alert-groups/{id}/unsilence", post(silences::unsilence))
        .route("/alert-groups/{id}/{action}", post(alert_groups::command))
        .route("/silences", get(silences::list))
        .route("/silences/{integration}/{silence}", delete(silences::remove))
        .route("/integrations/{id}/test-alertmanager", post(silences::test))
        .route("/integrations", get(integrations::list).post(integrations::create))
        .route(
            "/integrations/{id}",
            patch(integrations::update).delete(integrations::remove),
        )
        .route("/integrations/{id}/rotate-token", post(integrations::rotate_token))
        .route("/routes", get(routing::list).post(routing::create))
        .route("/routes/test", post(routing::test))
        .route("/routes/{id}", patch(routing::update).delete(routing::remove))
        .route("/audit-log", get(audit_log::list))
        .route("/snapshots", get(snapshots::list))
        .route("/snapshots/{id}", get(snapshots::details))
        .route("/snapshots/{id}/replay", post(snapshots::replay))
        .route("/destinations", get(destinations::list).post(destinations::create))
        .route(
            "/destinations/{id}",
            patch(destinations::update).delete(destinations::remove),
        )
        .route("/destinations/{id}/test", post(destinations::test))
        .route("/channels", get(channels::list).post(channels::create))
        .route("/channels/{id}", patch(channels::update).delete(channels::remove))
        .route("/channels/{id}/test", post(channels::test))
        .route("/channels/{id}/retry-failed", post(channels::retry_failed))
        .route("/oncall/schedules", get(oncall::list).post(oncall::create))
        .route("/oncall/schedules/{id}", patch(oncall::update).delete(oncall::remove))
        .route("/oncall/schedules/{id}/shifts", get(oncall::shifts))
        .route("/oncall/schedules/{id}/overrides", post(oncall::create_override))
        .route("/oncall/overrides/{id}", delete(oncall::delete_override))
        .route("/escalation-policies", get(escalation::list).post(escalation::create))
        .route(
            "/escalation-policies/{id}",
            patch(escalation::update).delete(escalation::remove),
        )
        .route("/incidents", get(incidents::list).post(incidents::create))
        .route(
            "/incidents/{id}",
            get(incidents::details)
                .patch(incidents::update)
                .delete(incidents::remove),
        )
        .route("/incidents/{id}/updates", post(incidents::post_update))
        .route("/incidents/{id}/notes", post(incidents::note))
        .route("/incidents/{id}/groups", post(incidents::attach))
        .route("/incidents/{id}/groups/{group_id}", delete(incidents::detach))
        .route("/incidents/{id}/responders", post(incidents::add_responder))
        .route(
            "/incidents/{id}/responders/{user_id}",
            delete(incidents::remove_responder),
        )
        .route("/incidents/{id}/join", post(incidents::join))
        .route("/incidents/stats", get(postmortems::stats))
        .route(
            "/incidents/{id}/postmortem",
            get(postmortems::get).put(postmortems::put),
        )
        .route("/incidents/{id}/postmortem.md", get(postmortems::markdown))
        .route("/incidents/{id}/postmortem/publish", post(postmortems::publish))
        .route("/incidents/{id}/postmortem/unpublish", post(postmortems::unpublish))
        .route("/incidents/{id}/postmortem/actions", post(postmortems::add_action))
        .route("/postmortem-actions", get(postmortems::list_actions))
        .route(
            "/postmortem-actions/{id}",
            patch(postmortems::update_action).delete(postmortems::remove_action),
        );

    let router = Router::new()
        .route("/healthz", get(|| async { "ok" }))
        .route("/metrics", get(crate::metrics::handler))
        .nest("/api", api)
        .layer(DefaultBodyLimit::max(10 * 1024 * 1024))
        .layer(TraceLayer::new_for_http())
        .layer(CatchPanicLayer::new())
        .with_state(state);

    NormalizePathLayer::trim_trailing_slash().layer(router)
}
