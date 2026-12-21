//! Escalation policy: GET/POST /api/escalation-policies, PATCH/DELETE /api/escalation-policies/{id}.
//! Xem được khi đăng nhập; chỉ Admin tạo / sửa / xoá. Tiến độ chạy nằm ở `crate::escalation`.
use crate::audit::{self, Entry};
use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::escalation::{MAX_REPEAT, MAX_STEPS, MAX_WAIT_MINUTES};
use crate::state::AppState;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::Json;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{FromRow, PgConnection};
use uuid::Uuid;

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct StepDto {
    schedule_id: Option<Uuid>,
    schedule_name: Option<String>,
    user_id: Option<Uuid>,
    user_name: Option<String>,
    /// Người cụ thể của bước: đã liên kết Telegram chưa, có bị khoá không (bước theo lịch: `false`).
    telegram_linked: bool,
    disabled: bool,
    wait_minutes: i32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PolicyDto {
    id: Uuid,
    name: String,
    /// Số lượt lặp thêm sau khi chạy hết các bước.
    repeat: i32,
    steps: Vec<StepDto>,
    /// Tên các Route đang dùng policy này.
    routes: Vec<String>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

#[derive(FromRow)]
struct PolicyRow {
    id: Uuid,
    name: String,
    repeat_count: i32,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

const SELECT_POLICY: &str = "SELECT id, name, repeat_count, created_at, updated_at FROM escalation_policies";

async fn build(conn: &mut PgConnection, row: PolicyRow) -> AppResult<PolicyDto> {
    let steps: Vec<StepDto> = sqlx::query_as(
        "SELECT st.schedule_id, s.name AS schedule_name, st.user_id, u.display_name AS user_name, \
           COALESCE(u.telegram_user_id IS NOT NULL, false) AS telegram_linked, \
           COALESCE(u.disabled_at IS NOT NULL, false) AS disabled, st.wait_minutes \
         FROM escalation_steps st LEFT JOIN oncall_schedules s ON s.id = st.schedule_id \
         LEFT JOIN users u ON u.id = st.user_id \
         WHERE st.policy_id = $1 ORDER BY st.position",
    )
    .bind(row.id)
    .fetch_all(&mut *conn)
    .await?;
    let routes: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM routes WHERE escalation_policy_id = $1 ORDER BY is_default, position, name",
    )
    .bind(row.id)
    .fetch_all(&mut *conn)
    .await?;
    Ok(PolicyDto {
        id: row.id,
        name: row.name,
        repeat: row.repeat_count,
        steps,
        routes,
        created_at: row.created_at,
        updated_at: row.updated_at,
    })
}

async fn fetch_one(conn: &mut PgConnection, id: Uuid, lock: bool) -> AppResult<PolicyDto> {
    let lock = if lock { " FOR UPDATE" } else { "" };
    let row: PolicyRow = sqlx::query_as(sqlx::AssertSqlSafe(format!("{SELECT_POLICY} WHERE id = $1{lock}")))
        .bind(id)
        .fetch_optional(&mut *conn)
        .await?
        .ok_or_else(|| AppError::NotFound("Không tìm thấy Escalation policy.".to_owned()))?;
    build(conn, row).await
}

/// Bản ghi Audit log: bước ghi bằng tên lịch / người.
fn audit_view(p: &PolicyDto) -> serde_json::Value {
    let steps: Vec<String> = p
        .steps
        .iter()
        .map(|s| match (&s.schedule_name, &s.user_name) {
            (Some(schedule), _) => format!("lịch {schedule}, chờ {} phút", s.wait_minutes),
            (None, Some(user)) => format!("{user}, chờ {} phút", s.wait_minutes),
            (None, None) => format!("?, chờ {} phút", s.wait_minutes),
        })
        .collect();
    json!({ "name": p.name, "repeat": p.repeat, "steps": steps })
}

pub async fn list(_user: CurrentUser, State(state): State<AppState>) -> AppResult<Json<Vec<PolicyDto>>> {
    let mut conn = state.pool.acquire().await?;
    let rows: Vec<PolicyRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!("{SELECT_POLICY} ORDER BY name")))
        .fetch_all(&mut *conn)
        .await?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        out.push(build(&mut conn, row).await?);
    }
    Ok(Json(out))
}

#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct StepInput {
    schedule_id: Option<Uuid>,
    user_id: Option<Uuid>,
    wait_minutes: i32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PolicyInput {
    name: Option<String>,
    repeat: Option<i32>,
    steps: Option<Vec<StepInput>>,
}

fn validate_name(name: &str) -> AppResult<()> {
    if name.is_empty() || name.chars().count() > 100 {
        return Err(AppError::BadRequest(
            "Tên Escalation policy từ 1 đến 100 ký tự.".to_owned(),
        ));
    }
    Ok(())
}

fn validate_repeat(repeat: i32) -> AppResult<i32> {
    if (0..=MAX_REPEAT).contains(&repeat) {
        Ok(repeat)
    } else {
        Err(AppError::BadRequest(format!("Lặp thêm từ 0 đến {MAX_REPEAT} lần.")))
    }
}

/// Bước: 1–10 bước, mỗi bước đúng một đích (lịch hoặc người), chờ 1–1440 phút. Lịch phải tồn tại; người phải là tài
/// khoản đang hoạt động (người đã có trong policy thì được giữ dù đã bị khoá, để Admin sửa dần).
async fn validate_steps(conn: &mut PgConnection, steps: &[StepInput], kept_users: &[Uuid]) -> AppResult<()> {
    if steps.is_empty() || steps.len() > MAX_STEPS {
        return Err(AppError::BadRequest(format!(
            "Escalation policy cần từ 1 đến {MAX_STEPS} bước."
        )));
    }
    for (i, step) in steps.iter().enumerate() {
        let n = i + 1;
        if step.schedule_id.is_some() == step.user_id.is_some() {
            return Err(AppError::BadRequest(format!(
                "Bước {n}: chọn một Lịch trực hoặc một người."
            )));
        }
        if !(1..=MAX_WAIT_MINUTES).contains(&step.wait_minutes) {
            return Err(AppError::BadRequest(format!(
                "Bước {n}: thời gian chờ từ 1 đến {MAX_WAIT_MINUTES} phút."
            )));
        }
        if let Some(id) = step.schedule_id {
            let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM oncall_schedules WHERE id = $1)")
                .bind(id)
                .fetch_one(&mut *conn)
                .await?;
            if !exists {
                return Err(AppError::BadRequest(format!("Bước {n}: không tìm thấy lịch trực.")));
            }
        }
        if let Some(id) = step.user_id {
            let active: Option<(String, bool)> =
                sqlx::query_as("SELECT display_name, disabled_at IS NULL FROM users WHERE id = $1")
                    .bind(id)
                    .fetch_optional(&mut *conn)
                    .await?;
            match active {
                None => return Err(AppError::BadRequest(format!("Bước {n}: không tìm thấy tài khoản."))),
                Some((name, false)) if !kept_users.contains(&id) => {
                    return Err(AppError::BadRequest(format!("Bước {n}: tài khoản {name} đã bị khoá.")))
                }
                _ => {}
            }
        }
    }
    Ok(())
}

async fn save_steps(conn: &mut PgConnection, id: Uuid, steps: &[StepInput]) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM escalation_steps WHERE policy_id = $1")
        .bind(id)
        .execute(&mut *conn)
        .await?;
    for (position, step) in steps.iter().enumerate() {
        sqlx::query(
            "INSERT INTO escalation_steps (policy_id, position, schedule_id, user_id, wait_minutes) \
             VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(id)
        .bind(position as i32)
        .bind(step.schedule_id)
        .bind(step.user_id)
        .bind(step.wait_minutes)
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

fn name_taken(error: AppError) -> AppError {
    match error {
        AppError::Conflict(_) => AppError::Conflict("Đã có Escalation policy trùng tên.".to_owned()),
        other => other,
    }
}

pub async fn create(
    user: CurrentUser,
    State(state): State<AppState>,
    Json(body): Json<PolicyInput>,
) -> AppResult<(StatusCode, Json<PolicyDto>)> {
    user.require_admin()?;
    let name = body.name.unwrap_or_default().trim().to_owned();
    validate_name(&name)?;
    let repeat = validate_repeat(body.repeat.unwrap_or(0))?;
    let steps = body.steps.unwrap_or_default();

    let id = Uuid::new_v4();
    let mut tx = state.pool.begin().await?;
    validate_steps(&mut tx, &steps, &[]).await?;
    sqlx::query("INSERT INTO escalation_policies (id, name, repeat_count) VALUES ($1, $2, $3)")
        .bind(id)
        .bind(&name)
        .bind(repeat)
        .execute(&mut *tx)
        .await
        .map_err(|e| name_taken(e.into()))?;
    save_steps(&mut tx, id, &steps).await?;
    let policy = fetch_one(&mut tx, id, false).await?;
    let entry = Entry::user(&user, "escalation_policy.create", "escalation_policy", id, &policy.name)
        .changes(audit::diff(None, Some(&audit_view(&policy)), &[]));
    audit::record(&mut tx, &entry).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(policy)))
}

/// Sửa policy không đụng tiến độ của nhóm đang chạy: nhóm giữ số thứ tự bước, bước vượt quá số bước mới thì coi như
/// đã báo hết (xem `crate::escalation::run`).
pub async fn update(
    user: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(body): Json<PolicyInput>,
) -> AppResult<Json<PolicyDto>> {
    user.require_admin()?;
    let mut tx = state.pool.begin().await?;
    let before = fetch_one(&mut tx, id, true).await?;
    let name = body
        .name
        .map(|n| n.trim().to_owned())
        .unwrap_or_else(|| before.name.clone());
    validate_name(&name)?;
    let repeat = validate_repeat(body.repeat.unwrap_or(before.repeat))?;
    sqlx::query("UPDATE escalation_policies SET name = $2, repeat_count = $3, updated_at = now() WHERE id = $1")
        .bind(id)
        .bind(&name)
        .bind(repeat)
        .execute(&mut *tx)
        .await
        .map_err(|e| name_taken(e.into()))?;
    if let Some(steps) = body.steps {
        let kept: Vec<Uuid> = before.steps.iter().filter_map(|s| s.user_id).collect();
        validate_steps(&mut tx, &steps, &kept).await?;
        save_steps(&mut tx, id, &steps).await?;
    }
    let after = fetch_one(&mut tx, id, false).await?;
    let entry = Entry::user(&user, "escalation_policy.update", "escalation_policy", id, &after.name)
        .changes(audit::diff(Some(&audit_view(&before)), Some(&audit_view(&after)), &[]));
    audit::record(&mut tx, &entry).await?;
    tx.commit().await?;
    Ok(Json(after))
}

pub async fn remove(user: CurrentUser, State(state): State<AppState>, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    user.require_admin()?;
    let mut tx = state.pool.begin().await?;
    let current = fetch_one(&mut tx, id, true).await?;
    if !current.routes.is_empty() {
        return Err(AppError::Conflict(format!(
            "Escalation policy đang được Route dùng: {}. Bỏ policy khỏi các Route đó trước.",
            current.routes.join(", ")
        )));
    }
    sqlx::query("DELETE FROM escalation_policies WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    let entry = Entry::user(
        &user,
        "escalation_policy.delete",
        "escalation_policy",
        id,
        &current.name,
    )
    .changes(audit::diff(Some(&audit_view(&current)), None, &[]));
    audit::record(&mut tx, &entry).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
