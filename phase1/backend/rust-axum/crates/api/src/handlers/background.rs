//! 평소 서비스를 대신하는 기능. 예약과 무관하게 같은 DB를 쓰는 요청이며,
//! 예약 폭주가 이 요청들의 지연에 번지는지를 측정하는 대상이다.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

use super::internal;
use crate::AppState;
use crate::auth::AuthUser;
use crate::db;
use crate::error::ApiError;

/// 한 번에 돌려주는 공지 수.
const NOTICES_LIMIT: u32 = 20;

/// `GET /api/v1/bg/notices` — 내 단지의 최신 공지.
pub async fn notices(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<Value>, ApiError> {
    let mut conn = db::acquire(&state).await?;
    let rows = sqlx::query!(
        "SELECT id AS `id!: u64`, title AS `title!: String`, \
                CAST(UNIX_TIMESTAMP(created_at) * 1000 AS UNSIGNED) AS `created_at_ms!: u64` \
         FROM notices WHERE complex_id = ? ORDER BY id DESC LIMIT ?",
        user.complex_id,
        NOTICES_LIMIT
    )
    .fetch_all(&mut *conn)
    .await
    .map_err(internal)?;
    let notices: Vec<Value> = rows
        .into_iter()
        .map(|row| json!({ "id": row.id, "title": row.title, "created_at_ms": row.created_at_ms }))
        .collect();
    Ok(Json(json!({ "notices": notices })))
}

/// `GET /api/v1/bg/me` — 내 정보. 일부러 DB에서 읽는다.
pub async fn me(State(state): State<AppState>, user: AuthUser) -> Result<Json<Value>, ApiError> {
    let mut conn = db::acquire(&state).await?;
    let row = sqlx::query!(
        "SELECT id AS `id!: u64`, login AS `login!: String`, name AS `name!: String`, \
                dong AS `dong!: String`, ho AS `ho!: String` \
         FROM users WHERE id = ? AND complex_id = ?",
        user.user_id,
        user.complex_id
    )
    .fetch_optional(&mut *conn)
    .await
    .map_err(internal)?
    .ok_or(ApiError::NotFound)?;
    Ok(Json(json!({
        "user_id": row.id,
        "login": row.login,
        "name": row.name,
        "dong": row.dong,
        "ho": row.ho,
    })))
}

/// `POST /api/v1/bg/visits` — 방문 기록 한 행을 남긴다(가벼운 쓰기).
pub async fn visit(State(state): State<AppState>, user: AuthUser) -> Result<Response, ApiError> {
    let mut conn = db::acquire(&state).await?;
    let done = sqlx::query!(
        "INSERT INTO visits (complex_id, user_id) VALUES (?, ?)",
        user.complex_id,
        user.user_id
    )
    .execute(&mut *conn)
    .await
    .map_err(internal)?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "id": done.last_insert_id() })),
    )
        .into_response())
}
