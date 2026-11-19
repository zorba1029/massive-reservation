//! 요청 처리기.

pub mod admin;
pub mod background;
pub mod catalog;
pub mod reservations;

use axum::extract::rejection::PathRejection;
use axum::extract::{FromRequestParts, Path};
use axum::http::request::Parts;
use serde::de::DeserializeOwned;
use sqlx::MySqlConnection;

use crate::AppState;
use crate::error::ApiError;
use crate::judge::db_error::{DbFailure, classify};

/// 요청 헤더 이름.
const IDEMPOTENCY_KEY_HEADER: &str = "idempotency-key";
/// 멱등 키의 최대 길이. `reservation_events.idem_key` 컬럼의 길이와 같다.
const IDEMPOTENCY_KEY_MAX_LEN: usize = 64;

/// 경로의 숫자 값. 숫자가 아니거나 범위를 넘으면 400으로 답한다.
pub struct PathParams<T>(pub T);

impl<T> FromRequestParts<AppState> for PathParams<T>
where
    T: DeserializeOwned + Send,
{
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let extracted: Result<Path<T>, PathRejection> =
            Path::from_request_parts(parts, state).await;
        match extracted {
            Ok(Path(value)) => Ok(Self(value)),
            Err(_) => Err(ApiError::BadRequest(
                "경로의 값이 올바르지 않습니다.".to_string(),
            )),
        }
    }
}

/// `Idempotency-Key` 헤더. 1~64자, ASCII 영숫자와 `-`, `_`만 허용한다.
pub struct IdempotencyKey(pub String);

impl FromRequestParts<AppState> for IdempotencyKey {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        _state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let value = parts.headers.get(IDEMPOTENCY_KEY_HEADER).ok_or_else(|| {
            ApiError::BadRequest("Idempotency-Key 헤더가 필요합니다.".to_string())
        })?;
        let key = value.to_str().unwrap_or_default();
        let valid = !key.is_empty()
            && key.len() <= IDEMPOTENCY_KEY_MAX_LEN
            && key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        if valid {
            Ok(Self(key.to_string()))
        } else {
            Err(ApiError::BadRequest(
                "Idempotency-Key는 1~64자의 영문, 숫자, '-', '_'만 쓸 수 있습니다.".to_string(),
            ))
        }
    }
}

/// 조회·평소 기능의 DB 오류. 연결을 얻지 못한 경우는 판정과 마찬가지로 `BUSY`로 답한다
/// (부하 테스트에서 "연결 부족"과 "고장"을 구분하기 위함이다). 그 밖의 오류는 로그에만 남기고 500으로 답한다.
pub fn internal(err: sqlx::Error) -> ApiError {
    if classify(&err) == DbFailure::ConnectionLost {
        return ApiError::Busy;
    }
    eprintln!("DB 오류: {err}");
    ApiError::Internal
}

/// 회차가 사용자의 단지에 속하는지 확인한다. 없으면 404, 다른 단지면 403.
pub async fn ensure_round_in_complex(
    conn: &mut MySqlConnection,
    round_id: u64,
    complex_id: u64,
) -> Result<(), ApiError> {
    let owner = sqlx::query_scalar!(
        "SELECT complex_id AS `complex_id!: u64` FROM rounds WHERE id = ?",
        round_id
    )
    .fetch_optional(&mut *conn)
    .await
    .map_err(internal)?;
    match owner {
        None => Err(ApiError::NotFound),
        Some(owner) if owner != complex_id => Err(ApiError::Forbidden),
        Some(_) => Ok(()),
    }
}
