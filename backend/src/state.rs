use crate::auth::Jwt;
use crate::config::ChannelsConfig;
use crate::messenger::telegram::Telegram;
use sqlx::PgPool;
use std::sync::Arc;

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub jwt: Arc<Jwt>,
    /// Có khi đã cấu hình Telegram:BotToken (kể cả khi Telegram:Enabled=false): dùng cho nút gửi tin thử.
    pub telegram: Option<Arc<Telegram>>,
    /// `Telegram:Actions`: cho phép liên kết tài khoản / bấm nút.
    pub telegram_actions: bool,
    /// Client gọi API Alertmanager (Silence sync).
    pub silences: crate::silences::Client,
    /// Email / Webhook (Channels:*, Smtp:*, PublicUrl): dùng chung cho worker và gửi thử.
    pub channels: Arc<ChannelsConfig>,
}
