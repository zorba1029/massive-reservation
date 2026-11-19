//! 예약, 취소, 내 예약.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use domain::Outcome;
use serde_json::{Value, json};

use super::{IdempotencyKey, PathParams, internal};
use crate::AppState;
use crate::auth::AuthUser;
use crate::db;
use crate::error::ApiError;
use crate::judge::{CancelInput, CancelResult, JudgeError, ReserveInput, ReserveResult};

/// 지표의 작업 종류 라벨.
const OP_RESERVE: &str = "reserve";
const OP_CANCEL: &str = "cancel";
/// 같은 멱등 키의 재요청에 이전 결과를 돌려준 경우의 라벨. 새로 처리한 것과 구분해 센다.
const REPLAYED: &str = "REPLAYED";

/// 판정 결과를 지표에 남긴다. 모든 요청이 정확히 한 번 세어지므로 종류별 합이 요청 수와 같다.
fn count(state: &AppState, op: &str, code: &str) {
    state
        .metrics
        .reservation_outcomes
        .with_label_values(&[op, code])
        .inc();
}

fn judge_error(state: &AppState, op: &str, err: JudgeError) -> ApiError {
    let api_error = match err {
        JudgeError::NotFound => ApiError::NotFound,
        JudgeError::Forbidden => ApiError::Forbidden,
        JudgeError::IdempotencyKeyReused => ApiError::IdempotencyKeyReused,
        JudgeError::Busy => ApiError::Busy,
        JudgeError::Unknown => ApiError::Unknown,
        JudgeError::Db(err) => internal(err),
    };
    count(state, op, api_error.code());
    api_error
}

/// `POST /api/v1/rounds/{round_id}/classes/{class_id}/reservations`
pub async fn reserve(
    State(state): State<AppState>,
    user: AuthUser,
    PathParams((round_id, class_id)): PathParams<(u64, u64)>,
    IdempotencyKey(idem_key): IdempotencyKey,
) -> Result<Response, ApiError> {
    let input = ReserveInput {
        complex_id: user.complex_id,
        user_id: user.user_id,
        round_id,
        class_id,
        idem_key: idem_key.clone(),
    };
    match state.judge.reserve(&input).await {
        Ok(ReserveResult::Confirmed {
            reservation_id,
            replayed,
        }) => {
            count(
                &state,
                OP_RESERVE,
                if replayed {
                    REPLAYED
                } else {
                    Outcome::Confirmed.as_str()
                },
            );
            // 같은 키의 재요청은 새로 만든 것이 아니므로 200으로 답한다.
            let status = if replayed {
                StatusCode::OK
            } else {
                StatusCode::CREATED
            };
            let body = json!({
                "code": Outcome::Confirmed.as_str(),
                "message": Outcome::Confirmed.message(),
                "reservation_id": reservation_id,
                "request_id": idem_key,
            });
            Ok((status, Json(body)).into_response())
        }
        Ok(ReserveResult::Rejected(outcome)) => {
            count(&state, OP_RESERVE, outcome.as_str());
            Err(ApiError::Rejected(outcome))
        }
        Err(err) => Err(judge_error(&state, OP_RESERVE, err)),
    }
}

/// `DELETE /api/v1/reservations/{reservation_id}`
pub async fn cancel(
    State(state): State<AppState>,
    user: AuthUser,
    PathParams(reservation_id): PathParams<u64>,
    IdempotencyKey(idem_key): IdempotencyKey,
) -> Result<Json<Value>, ApiError> {
    let input = CancelInput {
        complex_id: user.complex_id,
        user_id: user.user_id,
        reservation_id,
        idem_key: idem_key.clone(),
    };
    match state.judge.cancel(&input).await {
        Ok(CancelResult::Cancelled { replayed }) => {
            count(
                &state,
                OP_CANCEL,
                if replayed {
                    REPLAYED
                } else {
                    Outcome::Cancelled.as_str()
                },
            );
            Ok(Json(json!({
                "code": Outcome::Cancelled.as_str(),
                "message": Outcome::Cancelled.message(),
                "request_id": idem_key,
            })))
        }
        Ok(CancelResult::Rejected(outcome)) => {
            count(&state, OP_CANCEL, outcome.as_str());
            Err(ApiError::Rejected(outcome))
        }
        Err(err) => Err(judge_error(&state, OP_CANCEL, err)),
    }
}

/// `GET /api/v1/me/reservations` — 확정 상태인 내 예약.
pub async fn my_reservations(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<Value>, ApiError> {
    let mut conn = db::acquire(&state).await?;
    let rows = sqlx::query!(
        "SELECT r.id AS `reservation_id!: u64`, r.class_id AS `class_id!: u64`, \
                co.name AS `course_name!: String`, i.name AS `instructor_name!: String`, \
                c.days_mask AS `days_mask!: u8`, c.start_block AS `start_block!: u8`, \
                c.block_count AS `block_count!: u8` \
         FROM reservations r \
         JOIN classes c ON c.id = r.class_id \
         JOIN courses co ON co.id = c.course_id \
         JOIN instructors i ON i.id = c.instructor_id \
         WHERE r.user_id = ? AND r.complex_id = ? AND r.status = 'CONFIRMED' \
         ORDER BY r.class_id",
        user.user_id,
        user.complex_id
    )
    .fetch_all(&mut *conn)
    .await
    .map_err(internal)?;
    let reservations: Vec<Value> = rows
        .into_iter()
        .map(|row| {
            json!({
                "reservation_id": row.reservation_id,
                "class_id": row.class_id,
                "course_name": row.course_name,
                "instructor_name": row.instructor_name,
                "days_mask": row.days_mask,
                "start_block": row.start_block,
                "block_count": row.block_count,
                "status": Outcome::Confirmed.as_str(),
            })
        })
        .collect();
    Ok(Json(json!({ "reservations": reservations })))
}
