//! 관리 기능: 반별 현황 조회와 오픈·마감 시각 변경. 관리자만, 자기 단지만.

use axum::Json;
use axum::extract::State;
use axum::extract::rejection::JsonRejection;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{PathParams, ensure_round_in_complex, internal};
use crate::AppState;
use crate::auth::AdminUser;
use crate::db;
use crate::error::ApiError;

/// `GET /api/v1/admin/rounds/{round_id}/status`
pub async fn status(
    State(state): State<AppState>,
    AdminUser(admin): AdminUser,
    PathParams(round_id): PathParams<u64>,
) -> Result<Json<Value>, ApiError> {
    let mut conn = db::acquire(&state).await?;
    ensure_round_in_complex(&mut conn, round_id, admin.complex_id).await?;
    let round = sqlx::query!(
        "SELECT CAST(UNIX_TIMESTAMP(open_at) * 1000 AS UNSIGNED) AS `open_at_ms!: u64`, \
                CAST(UNIX_TIMESTAMP(close_at) * 1000 AS UNSIGNED) AS `close_at_ms!: u64` \
         FROM rounds WHERE id = ?",
        round_id
    )
    .fetch_one(&mut *conn)
    .await
    .map_err(internal)?;
    let rows = sqlx::query!(
        "SELECT c.id AS `class_id!: u64`, co.name AS `course_name!: String`, \
                c.capacity AS `capacity!: u32`, c.reserved AS `reserved!: u32` \
         FROM classes c JOIN courses co ON co.id = c.course_id \
         WHERE c.round_id = ? ORDER BY c.id",
        round_id
    )
    .fetch_all(&mut *conn)
    .await
    .map_err(internal)?;
    let classes: Vec<Value> = rows
        .into_iter()
        .map(|row| {
            json!({
                "class_id": row.class_id,
                "course_name": row.course_name,
                "capacity": row.capacity,
                "reserved": row.reserved,
            })
        })
        .collect();
    Ok(Json(json!({
        "round_id": round_id,
        "open_at_ms": round.open_at_ms,
        "close_at_ms": round.close_at_ms,
        "classes": classes,
    })))
}

/// 받을 수 있는 가장 늦은 시각: 2100-01-01 00:00:00 UTC. DB가 표현할 수 없는 값을 미리 거른다.
const MAX_TIME_MS: u64 = 4_102_444_800_000;

#[derive(Debug, Deserialize)]
pub struct ScheduleRequest {
    open_at_ms: u64,
    close_at_ms: u64,
}

/// `PUT /api/v1/admin/rounds/{round_id}/schedule`
pub async fn set_schedule(
    State(state): State<AppState>,
    AdminUser(admin): AdminUser,
    PathParams(round_id): PathParams<u64>,
    body: Result<Json<ScheduleRequest>, JsonRejection>,
) -> Result<Json<Value>, ApiError> {
    let Json(request) = body.map_err(|_| {
        ApiError::BadRequest("open_at_ms와 close_at_ms를 JSON으로 보내야 합니다.".to_string())
    })?;
    if request.close_at_ms > MAX_TIME_MS {
        return Err(ApiError::BadRequest(
            "시각이 허용 범위를 벗어났습니다.".to_string(),
        ));
    }
    if request.close_at_ms <= request.open_at_ms {
        return Err(ApiError::BadRequest(
            "마감 시각은 오픈 시각보다 뒤여야 합니다.".to_string(),
        ));
    }
    let mut conn = db::acquire(&state).await?;
    ensure_round_in_complex(&mut conn, round_id, admin.complex_id).await?;
    sqlx::query!(
        "UPDATE rounds SET open_at = FROM_UNIXTIME(? * 0.001), close_at = FROM_UNIXTIME(? * 0.001) WHERE id = ?",
        request.open_at_ms,
        request.close_at_ms,
        round_id
    )
    .execute(&mut *conn)
    .await
    .map_err(internal)?;
    Ok(Json(json!({
        "round_id": round_id,
        "open_at_ms": request.open_at_ms,
        "close_at_ms": request.close_at_ms,
    })))
}
