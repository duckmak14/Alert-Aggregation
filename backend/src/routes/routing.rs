//! Route: GET/POST /api/routes, PATCH/DELETE /api/routes/{id}, POST /api/routes/test.
//! Route đầu tiên khớp (theo `position`) thắng; Route mặc định luôn đứng cuối, không có matcher, không xoá được.
use crate::alertmanager::{severity_level, Labels};
use crate::audit::{self, Entry};
use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::groups::{self, load_routes};
use crate::matchers::{self, valid_label_name};
use crate::messenger;
use crate::routes::destinations::double_option;
use crate::state::AppState;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::Json;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::{AssertSqlSafe, FromRow, PgConnection};
use uuid::Uuid;

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct RouteDto {
    id: Uuid,
    name: String,
    position: i32,
    matchers: Vec<String>,
    group_by: Vec<String>,
    reopen_window_minutes: i32,
    is_default: bool,
    enabled: bool,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    open_groups: i64,
    destination_id: Option<Uuid>,
    ack_timeout_minutes: Option<i32>,
    reminder_minutes: Option<i32>,
    /// Lịch trực của Route: tin gốc nhóm đang mở hiện người đang trực.
    oncall_schedule_id: Option<Uuid>,
    /// Escalation policy của Route (L2): có thì không chạy Reminder.
    escalation_policy_id: Option<Uuid>,
}

// Chỉ ghép với hằng số và literal (tham số luôn đi qua `bind`), nên bọc `AssertSqlSafe` an toàn.
const SELECT_ROUTE: &str = "SELECT r.id, r.name, r.position, r.matchers, r.group_by, r.reopen_window_minutes, \
     r.is_default, r.enabled, r.created_at, r.updated_at, r.destination_id, r.ack_timeout_minutes, r.reminder_minutes, \
     r.oncall_schedule_id, r.escalation_policy_id, (SELECT COUNT(*) FROM alert_groups g WHERE g.route_id = r.id AND g.status <> 'resolved') AS open_groups \
     FROM routes r";

/// `lock`: khoá dòng để đọc bản trước cho Audit log. `NO KEY UPDATE` không chặn worker (FK từ alert_groups chỉ cần
/// KEY SHARE). Thứ tự khoá luôn là dòng Route rồi mới `groups::lock`.
async fn fetch_one(conn: &mut PgConnection, id: Uuid, lock: bool) -> AppResult<RouteDto> {
    let lock = if lock { " FOR NO KEY UPDATE OF r" } else { "" };
    sqlx::query_as(AssertSqlSafe(format!("{SELECT_ROUTE} WHERE r.id = $1{lock}")))
        .bind(id)
        .fetch_optional(conn)
        .await?
        .ok_or_else(|| AppError::NotFound("Không tìm thấy Route.".to_owned()))
}

/// Trường tính toán: không phải thay đổi của người dùng.
const AUDIT_IGNORED: [&str; 1] = ["openGroups"];

pub async fn list(_user: CurrentUser, State(state): State<AppState>) -> AppResult<Json<Vec<RouteDto>>> {
    let items = sqlx::query_as(AssertSqlSafe(format!(
        "{SELECT_ROUTE} ORDER BY r.is_default, r.position, r.name"
    )))
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(items))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteInput {
    name: Option<String>,
    position: Option<i32>,
    matchers: Option<Vec<String>>,
    group_by: Option<Vec<String>>,
    reopen_window_minutes: Option<i32>,
    enabled: Option<bool>,
    /// Không gửi = giữ nguyên; `null` = thôi gửi Telegram.
    #[serde(default, deserialize_with = "double_option")]
    destination_id: Option<Option<Uuid>>,
    /// Không gửi = giữ nguyên; `null` = tắt.
    #[serde(default, deserialize_with = "double_option")]
    ack_timeout_minutes: Option<Option<i32>>,
    #[serde(default, deserialize_with = "double_option")]
    reminder_minutes: Option<Option<i32>>,
    /// Không gửi = giữ nguyên; `null` = bỏ lịch trực.
    #[serde(default, deserialize_with = "double_option")]
    oncall_schedule_id: Option<Option<Uuid>>,
    /// Không gửi = giữ nguyên; `null` = bỏ escalation.
    #[serde(default, deserialize_with = "double_option")]
    escalation_policy_id: Option<Option<Uuid>>,
}

async fn check_destination(state: &AppState, id: Option<Uuid>) -> AppResult<()> {
    let Some(id) = id else {
        return Ok(());
    };
    let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM destinations WHERE id = $1)")
        .bind(id)
        .fetch_one(&state.pool)
        .await?;
    if exists {
        Ok(())
    } else {
        Err(AppError::BadRequest("Không tìm thấy Destination.".to_owned()))
    }
}

async fn check_schedule(state: &AppState, id: Option<Uuid>) -> AppResult<()> {
    let Some(id) = id else {
        return Ok(());
    };
    let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM oncall_schedules WHERE id = $1)")
        .bind(id)
        .fetch_one(&state.pool)
        .await?;
    if exists {
        Ok(())
    } else {
        Err(AppError::BadRequest("Không tìm thấy lịch trực.".to_owned()))
    }
}

async fn check_policy(state: &AppState, id: Option<Uuid>) -> AppResult<()> {
    let Some(id) = id else {
        return Ok(());
    };
    let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM escalation_policies WHERE id = $1)")
        .bind(id)
        .fetch_one(&state.pool)
        .await?;
    if exists {
        Ok(())
    } else {
        Err(AppError::BadRequest("Không tìm thấy Escalation policy.".to_owned()))
    }
}

/// Chuẩn hoá matcher (dạng `name="value"`) và Group key; báo lỗi dễ hiểu.
fn normalize(matchers: Vec<String>, group_by: Vec<String>) -> AppResult<(Vec<String>, Vec<String>)> {
    let parsed = matchers::parse_all(&matchers).map_err(AppError::BadRequest)?;
    let mut labels: Vec<String> = Vec::new();
    for label in group_by
        .into_iter()
        .map(|l| l.trim().to_owned())
        .filter(|l| !l.is_empty())
    {
        if !valid_label_name(&label) {
            return Err(AppError::BadRequest(format!(
                "Group key: tên label không hợp lệ `{label}`."
            )));
        }
        if !labels.contains(&label) {
            labels.push(label);
        }
    }
    Ok((parsed.iter().map(ToString::to_string).collect(), labels))
}

/// Ack timeout / Reminder: `None` = tắt, còn lại 1–10080 phút.
fn validate_optional_minutes(minutes: Option<i32>, label: &str) -> AppResult<Option<i32>> {
    match minutes {
        Some(m) if !(1..=7 * 24 * 60).contains(&m) => Err(AppError::BadRequest(format!(
            "{label} từ 1 đến 10080 phút (để trống là tắt)."
        ))),
        other => Ok(other),
    }
}

fn validate_window(minutes: i32) -> AppResult<i32> {
    if (0..=7 * 24 * 60).contains(&minutes) {
        Ok(minutes)
    } else {
        Err(AppError::BadRequest("Reopen window từ 0 đến 10080 phút.".to_owned()))
    }
}

pub async fn create(
    user: CurrentUser,
    State(state): State<AppState>,
    Json(body): Json<RouteInput>,
) -> AppResult<(StatusCode, Json<RouteDto>)> {
    user.require_admin()?;
    let name = body.name.unwrap_or_default().trim().to_owned();
    if name.is_empty() {
        return Err(AppError::BadRequest("Nhập tên Route.".to_owned()));
    }
    let (matchers, group_by) = normalize(
        body.matchers.unwrap_or_default(),
        body.group_by.unwrap_or_else(|| vec!["alertname".to_owned()]),
    )?;
    if matchers.is_empty() {
        return Err(AppError::BadRequest(
            "Route cần ít nhất một matcher (Route mặc định đã bắt mọi alert).".to_owned(),
        ));
    }
    let destination_id = body.destination_id.flatten();
    check_destination(&state, destination_id).await?;
    let schedule_id = body.oncall_schedule_id.flatten();
    check_schedule(&state, schedule_id).await?;
    let policy_id = body.escalation_policy_id.flatten();
    check_policy(&state, policy_id).await?;
    let id = Uuid::new_v4();
    let mut tx = state.pool.begin().await?;
    sqlx::query(
        "INSERT INTO routes (id, name, position, matchers, group_by, reopen_window_minutes, enabled, destination_id, \
           ack_timeout_minutes, reminder_minutes, oncall_schedule_id, escalation_policy_id) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
    )
    .bind(id)
    .bind(&name)
    .bind(body.position.unwrap_or(100))
    .bind(&matchers)
    .bind(&group_by)
    .bind(validate_window(body.reopen_window_minutes.unwrap_or(60))?)
    .bind(body.enabled.unwrap_or(true))
    .bind(destination_id)
    .bind(validate_optional_minutes(
        body.ack_timeout_minutes.flatten(),
        "Ack timeout",
    )?)
    .bind(validate_optional_minutes(body.reminder_minutes.flatten(), "Reminder")?)
    .bind(schedule_id)
    .bind(policy_id)
    .execute(&mut *tx)
    .await?;
    let route = fetch_one(&mut tx, id, false).await?;
    let entry = Entry::user(&user, "route.create", "route", id, &route.name).changes(audit::diff(
        None,
        Some(&audit::json_of(&route)),
        &AUDIT_IGNORED,
    ));
    audit::record(&mut tx, &entry).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(route)))
}

pub async fn update(
    user: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(body): Json<RouteInput>,
) -> AppResult<Json<RouteDto>> {
    user.require_admin()?;
    let mut tx = state.pool.begin().await?;
    let current = fetch_one(&mut tx, id, true).await?;
    let before = audit::json_of(&current);
    let name = body.name.map(|n| n.trim().to_owned()).unwrap_or(current.name);
    if name.is_empty() {
        return Err(AppError::BadRequest("Nhập tên Route.".to_owned()));
    }
    let (matchers, group_by) = normalize(
        body.matchers.unwrap_or(current.matchers),
        body.group_by.unwrap_or(current.group_by),
    )?;
    if current.is_default && !matchers.is_empty() {
        return Err(AppError::BadRequest("Route mặc định không có matcher.".to_owned()));
    }
    if !current.is_default && matchers.is_empty() {
        return Err(AppError::BadRequest("Route cần ít nhất một matcher.".to_owned()));
    }
    let destination_id = body.destination_id.unwrap_or(current.destination_id);
    check_destination(&state, destination_id).await?;
    let destination_changed = destination_id != current.destination_id;
    let schedule_id = body.oncall_schedule_id.unwrap_or(current.oncall_schedule_id);
    check_schedule(&state, schedule_id).await?;
    let schedule_changed = schedule_id != current.oncall_schedule_id;
    // Đổi / bỏ policy: tiến độ nhóm đang chạy do sweep xử lý (bỏ policy → xoá tiến độ), không cần sửa nhóm ở đây.
    let policy_id = body.escalation_policy_id.unwrap_or(current.escalation_policy_id);
    check_policy(&state, policy_id).await?;

    // Gán Destination tạo tin cho các nhóm đang mở: chạy dưới groups::lock như mọi đường ghi liên quan Alert Group.
    if destination_changed || schedule_changed {
        groups::lock(&mut tx).await?;
    }
    // Đổi Group key không gộp / tách các nhóm đang mở: chỉ áp dụng cho alert mới.
    sqlx::query(
        "UPDATE routes SET name = $2, position = $3, matchers = $4, group_by = $5, reopen_window_minutes = $6, \
           enabled = $7, destination_id = $8, ack_timeout_minutes = $9, reminder_minutes = $10, \
           oncall_schedule_id = $11, escalation_policy_id = $12, updated_at = now() \
         WHERE id = $1",
    )
    .bind(id)
    .bind(&name)
    .bind(body.position.unwrap_or(current.position))
    .bind(&matchers)
    .bind(&group_by)
    .bind(validate_window(
        body.reopen_window_minutes.unwrap_or(current.reopen_window_minutes),
    )?)
    .bind(current.is_default || body.enabled.unwrap_or(current.enabled))
    .bind(destination_id)
    .bind(validate_optional_minutes(
        body.ack_timeout_minutes.unwrap_or(current.ack_timeout_minutes),
        "Ack timeout",
    )?)
    .bind(validate_optional_minutes(
        body.reminder_minutes.unwrap_or(current.reminder_minutes),
        "Reminder",
    )?)
    .bind(schedule_id)
    .bind(policy_id)
    .execute(&mut *tx)
    .await?;
    if destination_changed && destination_id.is_some() {
        // Tin đã có của nhóm cũ vẫn ở nơi cũ; chỉ nhóm đang mở chưa có tin được gửi bù tin gốc.
        let attached = messenger::attach_open_groups(&mut tx, id).await?;
        tracing::info!(route = %id, attached, "gán Destination cho Route");
    }
    if schedule_changed {
        // Tin gốc nhóm đang mở thêm / bỏ / đổi dòng "Trực:".
        crate::oncall::mark_route_groups(&mut tx, id).await?;
    }
    let after = fetch_one(&mut tx, id, false).await?;
    let entry = Entry::user(&user, "route.update", "route", id, &after.name).changes(audit::diff(
        Some(&before),
        Some(&audit::json_of(&after)),
        &AUDIT_IGNORED,
    ));
    audit::record(&mut tx, &entry).await?;
    tx.commit().await?;
    Ok(Json(after))
}

pub async fn remove(user: CurrentUser, State(state): State<AppState>, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    user.require_admin()?;
    let mut tx = state.pool.begin().await?;
    let not_found = || AppError::BadRequest("Không tìm thấy Route, hoặc đó là Route mặc định.".to_owned());
    let current = match fetch_one(&mut tx, id, false).await {
        Err(AppError::NotFound(_)) => return Err(not_found()),
        other => other?,
    };
    let result = sqlx::query("DELETE FROM routes WHERE id = $1 AND NOT is_default")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    if result.rows_affected() == 0 {
        return Err(not_found());
    }
    let entry = Entry::user(&user, "route.delete", "route", id, &current.name).changes(audit::diff(
        Some(&audit::json_of(&current)),
        None,
        &AUDIT_IGNORED,
    ));
    audit::record(&mut tx, &entry).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct TestInput {
    labels: Labels,
}

/// Thử một bộ label: Route nào bắt, Group key và tiêu đề nhóm ra sao.
pub async fn test(
    _user: CurrentUser,
    State(state): State<AppState>,
    Json(body): Json<TestInput>,
) -> AppResult<Json<Value>> {
    let mut conn = state.pool.acquire().await?;
    let routes = load_routes(&mut conn).await?;
    let route = matchers::select(&routes, &body.labels)
        .ok_or_else(|| AppError::Internal(anyhow::anyhow!("thiếu Route mặc định")))?;
    let key = route.group_key(&body.labels);
    let alertname = body.labels.get("alertname").map(String::as_str).unwrap_or("unknown");
    Ok(Json(json!({
        "routeId": route.id,
        "routeName": route.name,
        "groupKey": key.values,
        "title": route.title(&key, alertname),
        "severity": severity_level(body.labels.get("severity").map(String::as_str)),
    })))
}
