//! 조회: 현재 회차, 반 목록, 잔여석.

use axum::Json;
use axum::extract::State;
use serde_json::{Value, json};

use super::{PathParams, ensure_round_in_complex, internal};
use crate::AppState;
use crate::auth::AuthUser;
use crate::config::AvailabilityMode;
use crate::db;
use crate::error::ApiError;

/// `GET /api/v1/rounds/current` — 내 단지의 가장 최근 회차. 시각은 DB의 시계 기준이다(판정과 같은 시계).
pub async fn current_round(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<Value>, ApiError> {
    let mut conn = db::acquire(&state).await?;
    let round = sqlx::query!(
        "SELECT id AS `round_id!: u64`, target_month AS `target_month!: String`, \
                max_per_user AS `max_per_user!: u32`, \
                CAST(UNIX_TIMESTAMP(open_at) * 1000 AS UNSIGNED) AS `open_at_ms!: u64`, \
                CAST(UNIX_TIMESTAMP(close_at) * 1000 AS UNSIGNED) AS `close_at_ms!: u64`, \
                CAST(UNIX_TIMESTAMP(NOW(3)) * 1000 AS UNSIGNED) AS `server_time_ms!: u64` \
         FROM rounds WHERE complex_id = ? ORDER BY open_at DESC, id DESC LIMIT 1",
        user.complex_id
    )
    .fetch_optional(&mut *conn)
    .await
    .map_err(internal)?
    .ok_or(ApiError::NotFound)?;
    Ok(Json(json!({
        "round_id": round.round_id,
        "target_month": round.target_month,
        "open_at_ms": round.open_at_ms,
        "close_at_ms": round.close_at_ms,
        "max_per_user": round.max_per_user,
        "server_time_ms": round.server_time_ms,
    })))
}

/// `GET /api/v1/rounds/{round_id}/classes` — 반 목록과 시간표.
pub async fn classes(
    State(state): State<AppState>,
    user: AuthUser,
    PathParams(round_id): PathParams<u64>,
) -> Result<Json<Value>, ApiError> {
    let mut conn = db::acquire(&state).await?;
    ensure_round_in_complex(&mut conn, round_id, user.complex_id).await?;
    let rows = sqlx::query!(
        "SELECT c.id AS `class_id!: u64`, co.name AS `course_name!: String`, i.name AS `instructor_name!: String`, \
                c.days_mask AS `days_mask!: u8`, c.start_block AS `start_block!: u8`, \
                c.block_count AS `block_count!: u8`, c.capacity AS `capacity!: u32` \
         FROM classes c \
         JOIN courses co ON co.id = c.course_id \
         JOIN instructors i ON i.id = c.instructor_id \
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
                "instructor_name": row.instructor_name,
                "days_mask": row.days_mask,
                "start_block": row.start_block,
                "block_count": row.block_count,
                "capacity": row.capacity,
            })
        })
        .collect();
    Ok(Json(json!({ "classes": classes })))
}

/// `GET /api/v1/rounds/{round_id}/availability` — 회차 전체 반의 잔여석.
///
/// 기본(`AVAILABILITY=counter`)은 반의 좌석 수(`reserved`)를 쿼리 한 번으로 읽는다.
/// `AVAILABILITY=per_class`는 비교 대상 **[가정]**: 반마다 확정 수를 센다. 응답 형식은 같다.
pub async fn availability(
    State(state): State<AppState>,
    user: AuthUser,
    PathParams(round_id): PathParams<u64>,
) -> Result<Json<Value>, ApiError> {
    let mut conn = db::acquire(&state).await?;
    ensure_round_in_complex(&mut conn, round_id, user.complex_id).await?;
    if state.config.availability_mode == AvailabilityMode::PerClass {
        return availability_per_class(&mut conn, round_id).await;
    }
    let rows = sqlx::query!(
        "SELECT id AS `class_id!: u64`, CAST(capacity - reserved AS SIGNED) AS `remaining!: i64`, \
                CAST(UNIX_TIMESTAMP(NOW(3)) * 1000 AS UNSIGNED) AS `as_of_ms!: u64` \
         FROM classes WHERE round_id = ? ORDER BY id",
        round_id
    )
    .fetch_all(&mut *conn)
    .await
    .map_err(internal)?;
    let as_of_ms = rows.first().map(|row| row.as_of_ms).unwrap_or(0);
    let classes: Vec<Value> = rows
        .into_iter()
        .map(|row| json!({ "class_id": row.class_id, "remaining": row.remaining }))
        .collect();
    Ok(Json(json!({ "as_of_ms": as_of_ms, "classes": classes })))
}

/// 반 목록을 읽은 뒤, 반마다 쿼리 한 번으로 확정 수를 세어 `정원 − 확정 수`를 돌려준다.
async fn availability_per_class(
    conn: &mut sqlx::MySqlConnection,
    round_id: u64,
) -> Result<Json<Value>, ApiError> {
    let rows = sqlx::query!(
        "SELECT id AS `class_id!: u64`, capacity AS `capacity!: u32`, \
                CAST(UNIX_TIMESTAMP(NOW(3)) * 1000 AS UNSIGNED) AS `as_of_ms!: u64` \
         FROM classes WHERE round_id = ? ORDER BY id",
        round_id
    )
    .fetch_all(&mut *conn)
    .await
    .map_err(internal)?;
    let as_of_ms = rows.first().map(|row| row.as_of_ms).unwrap_or(0);
    let mut classes = Vec::with_capacity(rows.len());
    for row in rows {
        let confirmed = sqlx::query_scalar!(
            "SELECT COUNT(*) AS `n!: i64` FROM reservations \
             WHERE class_id = ? AND status = 'CONFIRMED'",
            row.class_id
        )
        .fetch_one(&mut *conn)
        .await
        .map_err(internal)?;
        let remaining = i64::from(row.capacity) - confirmed;
        classes.push(json!({ "class_id": row.class_id, "remaining": remaining }));
    }
    Ok(Json(json!({ "as_of_ms": as_of_ms, "classes": classes })))
}
