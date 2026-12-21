//! Lịch trực: GET/POST /api/oncall/schedules, PATCH/DELETE /api/oncall/schedules/{id},
//! GET /api/oncall/schedules/{id}/shifts, POST /api/oncall/schedules/{id}/overrides, DELETE /api/oncall/overrides/{id}.
//! Xem được khi đăng nhập; lịch chỉ Admin sửa; ca thay tạm: người dùng thường chỉ tạo cho chính mình.
use crate::audit::{self, Entry};
use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::groups;
use crate::oncall::{self, Segment};
use crate::state::AppState;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::Json;
use chrono::{DateTime, Duration, NaiveDate, NaiveTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{FromRow, PgConnection};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

const MAX_MEMBERS: usize = 50;
const MAX_OVERRIDE_DAYS: i64 = 31;

#[derive(Serialize, FromRow, Clone)]
#[serde(rename_all = "camelCase")]
pub struct MemberDto {
    user_id: Uuid,
    name: String,
    email: String,
    telegram_linked: bool,
    disabled: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SlotDto {
    user_id: Uuid,
    name: String,
    start: DateTime<Utc>,
    end: DateTime<Utc>,
    is_override: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleDto {
    id: Uuid,
    name: String,
    shift_days: i32,
    /// "HH:MM", giờ Việt Nam.
    handoff_time: String,
    /// "YYYY-MM-DD", giờ Việt Nam.
    start_date: String,
    members: Vec<MemberDto>,
    current: Option<SlotDto>,
    next: Option<SlotDto>,
    /// Tên các Route đang gắn lịch này.
    routes: Vec<String>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

#[derive(FromRow)]
struct ScheduleRow {
    id: Uuid,
    name: String,
    shift_days: i32,
    handoff_time: NaiveTime,
    start_date: NaiveDate,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

const SELECT_SCHEDULE: &str =
    "SELECT id, name, shift_days, handoff_time, start_date, created_at, updated_at FROM oncall_schedules";

async fn members_of(conn: &mut PgConnection, id: Uuid) -> sqlx::Result<Vec<MemberDto>> {
    sqlx::query_as(
        "SELECT u.id AS user_id, u.display_name AS name, u.email, (u.telegram_user_id IS NOT NULL) AS telegram_linked, \
           (u.disabled_at IS NOT NULL) AS disabled \
         FROM oncall_schedule_members m JOIN users u ON u.id = m.user_id \
         WHERE m.schedule_id = $1 ORDER BY m.position",
    )
    .bind(id)
    .fetch_all(conn)
    .await
}

/// Tên hiển thị theo id (người trực thay có thể không nằm trong danh sách thành viên).
async fn names(conn: &mut PgConnection, ids: &[Uuid]) -> sqlx::Result<HashMap<Uuid, String>> {
    let rows: Vec<(Uuid, String)> = sqlx::query_as("SELECT id, display_name FROM users WHERE id = ANY($1)")
        .bind(ids)
        .fetch_all(conn)
        .await?;
    Ok(rows.into_iter().collect())
}

fn slot(segment: Segment, names: &HashMap<Uuid, String>) -> SlotDto {
    SlotDto {
        name: names.get(&segment.user_id).cloned().unwrap_or_default(),
        user_id: segment.user_id,
        start: segment.start,
        end: segment.end,
        is_override: segment.override_id.is_some(),
    }
}

async fn build(conn: &mut PgConnection, row: ScheduleRow) -> AppResult<ScheduleDto> {
    let members = members_of(conn, row.id).await?;
    let (rotation, overrides) = oncall::load(conn, row.id)
        .await?
        .ok_or_else(|| AppError::NotFound("Không tìm thấy lịch trực.".to_owned()))?;
    let (current, next) = oncall::current_and_next(&rotation, &overrides, Utc::now());
    let ids: Vec<Uuid> = current.iter().chain(next.iter()).map(|s| s.user_id).collect();
    let names = names(conn, &ids).await?;
    let routes: Vec<String> =
        sqlx::query_scalar("SELECT name FROM routes WHERE oncall_schedule_id = $1 ORDER BY is_default, position, name")
            .bind(row.id)
            .fetch_all(&mut *conn)
            .await?;
    Ok(ScheduleDto {
        id: row.id,
        name: row.name,
        shift_days: row.shift_days,
        handoff_time: row.handoff_time.format("%H:%M").to_string(),
        start_date: row.start_date.format("%Y-%m-%d").to_string(),
        members,
        current: current.map(|s| slot(s, &names)),
        next: next.map(|s| slot(s, &names)),
        routes,
        created_at: row.created_at,
        updated_at: row.updated_at,
    })
}

async fn fetch_row(conn: &mut PgConnection, id: Uuid) -> AppResult<ScheduleRow> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!("{SELECT_SCHEDULE} WHERE id = $1")))
        .bind(id)
        .fetch_optional(conn)
        .await?
        .ok_or_else(|| AppError::NotFound("Không tìm thấy lịch trực.".to_owned()))
}

async fn fetch_one(conn: &mut PgConnection, id: Uuid) -> AppResult<ScheduleDto> {
    let row = fetch_row(conn, id).await?;
    build(conn, row).await
}

/// Bản ghi Audit log: chỉ các trường người dùng sửa, thành viên ghi bằng email.
fn audit_view(s: &ScheduleDto) -> serde_json::Value {
    json!({
        "name": s.name,
        "shiftDays": s.shift_days,
        "handoffTime": s.handoff_time,
        "startDate": s.start_date,
        "members": s.members.iter().map(|m| m.email.clone()).collect::<Vec<_>>(),
    })
}

pub async fn list(_user: CurrentUser, State(state): State<AppState>) -> AppResult<Json<Vec<ScheduleDto>>> {
    let mut conn = state.pool.acquire().await?;
    let rows: Vec<ScheduleRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!("{SELECT_SCHEDULE} ORDER BY name")))
        .fetch_all(&mut *conn)
        .await?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        out.push(build(&mut conn, row).await?);
    }
    Ok(Json(out))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleInput {
    name: Option<String>,
    member_ids: Option<Vec<Uuid>>,
    shift_days: Option<i32>,
    handoff_time: Option<String>,
    start_date: Option<String>,
}

fn validate_name(name: &str) -> AppResult<()> {
    if name.is_empty() || name.chars().count() > 100 {
        return Err(AppError::BadRequest("Tên lịch trực từ 1 đến 100 ký tự.".to_owned()));
    }
    Ok(())
}

fn validate_shift_days(days: i32) -> AppResult<i32> {
    if (1..=28).contains(&days) {
        Ok(days)
    } else {
        Err(AppError::BadRequest("Độ dài ca từ 1 đến 28 ngày.".to_owned()))
    }
}

fn parse_time(s: &str) -> AppResult<NaiveTime> {
    NaiveTime::parse_from_str(s.trim(), "%H:%M")
        .map_err(|_| AppError::BadRequest("Giờ bàn giao dạng HH:MM, ví dụ 09:00.".to_owned()))
}

fn parse_date(s: &str) -> AppResult<NaiveDate> {
    NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d")
        .map_err(|_| AppError::BadRequest("Ngày bắt đầu dạng YYYY-MM-DD.".to_owned()))
}

/// Thành viên: 1–50 người, không trùng, đều là tài khoản đang hoạt động (người đã có trong lịch thì được giữ dù đã bị
/// khoá, để Admin sửa thứ tự mà không phải bỏ họ ra ngay).
async fn validate_members(conn: &mut PgConnection, ids: &[Uuid], kept: &[Uuid]) -> AppResult<()> {
    if ids.is_empty() || ids.len() > MAX_MEMBERS {
        return Err(AppError::BadRequest(format!(
            "Lịch trực cần từ 1 đến {MAX_MEMBERS} người."
        )));
    }
    let unique: HashSet<&Uuid> = ids.iter().collect();
    if unique.len() != ids.len() {
        return Err(AppError::BadRequest(
            "Một người chỉ xuất hiện một lần trong lịch.".to_owned(),
        ));
    }
    let rows: Vec<(Uuid, String, bool)> =
        sqlx::query_as("SELECT id, display_name, (disabled_at IS NOT NULL) FROM users WHERE id = ANY($1)")
            .bind(ids)
            .fetch_all(conn)
            .await?;
    if rows.len() != ids.len() {
        return Err(AppError::BadRequest("Không tìm thấy một số tài khoản.".to_owned()));
    }
    if let Some((_, name, _)) = rows.iter().find(|(id, _, disabled)| *disabled && !kept.contains(id)) {
        return Err(AppError::BadRequest(format!(
            "Tài khoản {name} đã bị khoá, không xếp vào lịch được."
        )));
    }
    Ok(())
}

async fn save_members(conn: &mut PgConnection, id: Uuid, members: &[Uuid]) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM oncall_schedule_members WHERE schedule_id = $1")
        .bind(id)
        .execute(&mut *conn)
        .await?;
    for (position, user_id) in members.iter().enumerate() {
        sqlx::query("INSERT INTO oncall_schedule_members (schedule_id, position, user_id) VALUES ($1, $2, $3)")
            .bind(id)
            .bind(position as i32)
            .bind(user_id)
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

fn name_taken(error: AppError) -> AppError {
    match error {
        AppError::Conflict(_) => AppError::Conflict("Đã có lịch trực trùng tên.".to_owned()),
        other => other,
    }
}

pub async fn create(
    user: CurrentUser,
    State(state): State<AppState>,
    Json(body): Json<ScheduleInput>,
) -> AppResult<(StatusCode, Json<ScheduleDto>)> {
    user.require_admin()?;
    let name = body.name.unwrap_or_default().trim().to_owned();
    validate_name(&name)?;
    let members = body.member_ids.unwrap_or_default();
    let shift_days = validate_shift_days(body.shift_days.unwrap_or(7))?;
    let handoff = parse_time(body.handoff_time.as_deref().unwrap_or("09:00"))?;
    let start_date = match body.start_date.as_deref() {
        Some(s) => parse_date(s)?,
        None => Utc::now().with_timezone(&oncall::vn_offset()).date_naive(),
    };

    let id = Uuid::new_v4();
    let mut tx = state.pool.begin().await?;
    groups::lock(&mut tx).await?;
    validate_members(&mut tx, &members, &[]).await?;
    sqlx::query(
        "INSERT INTO oncall_schedules (id, name, shift_days, handoff_time, start_date) VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(id)
    .bind(&name)
    .bind(shift_days)
    .bind(handoff)
    .bind(start_date)
    .execute(&mut *tx)
    .await
    .map_err(|e| name_taken(e.into()))?;
    save_members(&mut tx, id, &members).await?;
    oncall::refresh(&mut tx, Some(id)).await?;
    let schedule = fetch_one(&mut tx, id).await?;
    let entry = Entry::user(&user, "oncall_schedule.create", "oncall_schedule", id, &schedule.name)
        .changes(audit::diff(None, Some(&audit_view(&schedule)), &[]));
    audit::record(&mut tx, &entry).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(schedule)))
}

pub async fn update(
    user: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(body): Json<ScheduleInput>,
) -> AppResult<Json<ScheduleDto>> {
    user.require_admin()?;
    let mut tx = state.pool.begin().await?;
    groups::lock(&mut tx).await?;
    let current = fetch_row(&mut tx, id).await?;
    let before = fetch_one(&mut tx, id).await?;
    let name = body.name.map(|n| n.trim().to_owned()).unwrap_or(current.name);
    validate_name(&name)?;
    let shift_days = validate_shift_days(body.shift_days.unwrap_or(current.shift_days))?;
    let handoff = match body.handoff_time.as_deref() {
        Some(s) => parse_time(s)?,
        None => current.handoff_time,
    };
    let start_date = match body.start_date.as_deref() {
        Some(s) => parse_date(s)?,
        None => current.start_date,
    };
    sqlx::query(
        "UPDATE oncall_schedules SET name = $2, shift_days = $3, handoff_time = $4, start_date = $5, \
           updated_at = now() WHERE id = $1",
    )
    .bind(id)
    .bind(&name)
    .bind(shift_days)
    .bind(handoff)
    .bind(start_date)
    .execute(&mut *tx)
    .await
    .map_err(|e| name_taken(e.into()))?;
    if let Some(members) = body.member_ids {
        let kept: Vec<Uuid> = before.members.iter().map(|m| m.user_id).collect();
        validate_members(&mut tx, &members, &kept).await?;
        save_members(&mut tx, id, &members).await?;
    }
    oncall::refresh(&mut tx, Some(id)).await?;
    // Đổi tên lịch không đổi người trực, nhưng tin gốc không ghi tên lịch nên không cần sửa tin.
    let after = fetch_one(&mut tx, id).await?;
    let entry = Entry::user(&user, "oncall_schedule.update", "oncall_schedule", id, &after.name).changes(audit::diff(
        Some(&audit_view(&before)),
        Some(&audit_view(&after)),
        &[],
    ));
    audit::record(&mut tx, &entry).await?;
    tx.commit().await?;
    Ok(Json(after))
}

pub async fn remove(user: CurrentUser, State(state): State<AppState>, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    user.require_admin()?;
    let mut tx = state.pool.begin().await?;
    groups::lock(&mut tx).await?;
    let current = fetch_one(&mut tx, id).await?;
    if !current.routes.is_empty() {
        return Err(AppError::Conflict(format!(
            "Lịch trực đang được Route dùng: {}. Bỏ lịch khỏi các Route đó trước.",
            current.routes.join(", ")
        )));
    }
    let policies: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT p.name FROM escalation_steps st JOIN escalation_policies p ON p.id = st.policy_id \
         WHERE st.schedule_id = $1 ORDER BY p.name",
    )
    .bind(id)
    .fetch_all(&mut *tx)
    .await?;
    if !policies.is_empty() {
        return Err(AppError::Conflict(format!(
            "Lịch trực đang được Escalation policy dùng: {}. Bỏ lịch khỏi các bước đó trước.",
            policies.join(", ")
        )));
    }
    sqlx::query("DELETE FROM oncall_schedules WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    let entry = Entry::user(&user, "oncall_schedule.delete", "oncall_schedule", id, &current.name)
        .changes(audit::diff(Some(&audit_view(&current)), None, &[]));
    audit::record(&mut tx, &entry).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct OverrideDto {
    id: Uuid,
    user_id: Uuid,
    user_name: String,
    starts_at: DateTime<Utc>,
    ends_at: DateTime<Utc>,
    created_by: Uuid,
    created_by_name: String,
    #[sqlx(skip)]
    can_delete: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShiftsDto {
    shifts: Vec<SlotDto>,
    overrides: Vec<OverrideDto>,
}

#[derive(Deserialize)]
pub struct ShiftsQuery {
    days: Option<i64>,
}

fn can_delete_override(user: &CurrentUser, o: &OverrideDto) -> bool {
    user.require_admin().is_ok() || o.created_by == user.id || o.user_id == user.id
}

const SELECT_OVERRIDE: &str = "SELECT o.id, o.user_id, u.display_name AS user_name, o.starts_at, o.ends_at, \
       o.created_by, c.display_name AS created_by_name \
     FROM oncall_overrides o JOIN users u ON u.id = o.user_id JOIN users c ON c.id = o.created_by";

/// Các ca từ bây giờ tới `days` ngày sau (mặc định 14, tối đa 60) và các ca thay tạm chưa kết thúc.
pub async fn shifts(
    user: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Query(query): Query<ShiftsQuery>,
) -> AppResult<Json<ShiftsDto>> {
    let days = query.days.unwrap_or(14);
    if !(1..=60).contains(&days) {
        return Err(AppError::BadRequest("days từ 1 đến 60.".to_owned()));
    }
    let mut conn = state.pool.acquire().await?;
    let (rotation, overrides) = oncall::load(&mut conn, id)
        .await?
        .ok_or_else(|| AppError::NotFound("Không tìm thấy lịch trực.".to_owned()))?;
    let now = Utc::now();
    // Lùi 32 ngày rồi bỏ các ca đã xong: ca đang diễn ra giữ giờ bắt đầu thật.
    let segments: Vec<_> = oncall::segments(
        &rotation,
        &overrides,
        now - Duration::days(32),
        now + Duration::days(days),
    )
    .into_iter()
    .filter(|s| s.end > now)
    .collect();
    let ids: Vec<Uuid> = segments.iter().map(|s| s.user_id).collect();
    let names = names(&mut conn, &ids).await?;
    let mut list: Vec<OverrideDto> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{SELECT_OVERRIDE} WHERE o.schedule_id = $1 AND o.ends_at > now() ORDER BY o.starts_at, o.created_at"
    )))
    .bind(id)
    .fetch_all(&mut *conn)
    .await?;
    for o in &mut list {
        o.can_delete = can_delete_override(&user, o);
    }
    Ok(Json(ShiftsDto {
        shifts: segments.into_iter().map(|s| slot(s, &names)).collect(),
        overrides: list,
    }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverrideInput {
    user_id: Option<Uuid>,
    starts_at: DateTime<Utc>,
    ends_at: DateTime<Utc>,
}

pub async fn create_override(
    user: CurrentUser,
    State(state): State<AppState>,
    Path(schedule_id): Path<Uuid>,
    Json(body): Json<OverrideInput>,
) -> AppResult<(StatusCode, Json<OverrideDto>)> {
    let target = body.user_id.unwrap_or(user.id);
    if target != user.id {
        user.require_admin().map_err(|_| {
            AppError::Denied("Chỉ Admin xếp người khác trực thay. Bạn chỉ nhận ca cho chính mình.".to_owned())
        })?;
    }
    if body.ends_at <= body.starts_at {
        return Err(AppError::BadRequest(
            "Thời điểm kết thúc phải sau thời điểm bắt đầu.".to_owned(),
        ));
    }
    if body.ends_at <= Utc::now() {
        return Err(AppError::BadRequest(
            "Ca thay tạm đã kết thúc trong quá khứ.".to_owned(),
        ));
    }
    if body.ends_at - body.starts_at > Duration::days(MAX_OVERRIDE_DAYS) {
        return Err(AppError::BadRequest(format!(
            "Ca thay tạm dài tối đa {MAX_OVERRIDE_DAYS} ngày."
        )));
    }

    let mut tx = state.pool.begin().await?;
    groups::lock(&mut tx).await?;
    let schedule = fetch_row(&mut tx, schedule_id).await?;
    let active: Option<bool> = sqlx::query_scalar("SELECT disabled_at IS NULL FROM users WHERE id = $1")
        .bind(target)
        .fetch_optional(&mut *tx)
        .await?;
    match active {
        None => return Err(AppError::BadRequest("Không tìm thấy tài khoản.".to_owned())),
        Some(false) => {
            return Err(AppError::BadRequest(
                "Tài khoản đã bị khoá, không trực thay được.".to_owned(),
            ))
        }
        Some(true) => {}
    }
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO oncall_overrides (id, schedule_id, user_id, starts_at, ends_at, created_by) \
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(id)
    .bind(schedule_id)
    .bind(target)
    .bind(body.starts_at)
    .bind(body.ends_at)
    .bind(user.id)
    .execute(&mut *tx)
    .await?;
    oncall::refresh(&mut tx, Some(schedule_id)).await?;
    let mut created: OverrideDto = sqlx::query_as(sqlx::AssertSqlSafe(format!("{SELECT_OVERRIDE} WHERE o.id = $1")))
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
    created.can_delete = true;
    let entry = Entry::user(
        &user,
        "oncall_override.create",
        "oncall_schedule",
        schedule_id,
        &schedule.name,
    )
    .changes(json!({
        "user": { "from": null, "to": created.user_name },
        "startsAt": { "from": null, "to": created.starts_at },
        "endsAt": { "from": null, "to": created.ends_at },
    }));
    audit::record(&mut tx, &entry).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(created)))
}

pub async fn delete_override(
    user: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> AppResult<StatusCode> {
    let mut tx = state.pool.begin().await?;
    groups::lock(&mut tx).await?;
    let current: OverrideDto = sqlx::query_as(sqlx::AssertSqlSafe(format!("{SELECT_OVERRIDE} WHERE o.id = $1")))
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| AppError::NotFound("Không tìm thấy ca thay tạm.".to_owned()))?;
    if !can_delete_override(&user, &current) {
        return Err(AppError::Denied(
            "Chỉ Admin, người tạo hoặc người trực thay mới xoá được ca thay tạm.".to_owned(),
        ));
    }
    let (schedule_id, schedule_name): (Uuid, String) = sqlx::query_as(
        "SELECT s.id, s.name FROM oncall_overrides o JOIN oncall_schedules s ON s.id = o.schedule_id WHERE o.id = $1",
    )
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM oncall_overrides WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    oncall::refresh(&mut tx, Some(schedule_id)).await?;
    let entry = Entry::user(
        &user,
        "oncall_override.delete",
        "oncall_schedule",
        schedule_id,
        &schedule_name,
    )
    .changes(json!({
        "user": { "from": current.user_name, "to": null },
        "startsAt": { "from": current.starts_at, "to": null },
        "endsAt": { "from": current.ends_at, "to": null },
    }));
    audit::record(&mut tx, &entry).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
