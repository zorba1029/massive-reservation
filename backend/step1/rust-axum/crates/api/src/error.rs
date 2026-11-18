//! API 오류와 HTTP 응답의 대응. 본문은 항상 `{"code": ..., "message": ...}`이다.

use axum::Json;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use domain::Outcome;
use serde_json::json;

/// `BUSY` 응답이 권하는 재시도 대기 시간(초).
const BUSY_RETRY_AFTER_SEC: &str = "1";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiError {
    /// 요청 형식이 잘못됐다. 사용자에게 보여 줄 설명을 담는다.
    BadRequest(String),
    Unauthorized,
    Forbidden,
    NotFound,
    /// 같은 멱등 키로 다른 반·다른 작업을 요청했다.
    IdempotencyKeyReused,
    /// 교착·잠금 대기로 처리하지 못했다. 아무것도 바뀌지 않았다.
    Busy,
    /// 커밋 결과를 확인하지 못했다.
    Unknown,
    /// 업무상 거절.
    Rejected(Outcome),
    /// 예상하지 못한 오류. 원인은 로그에만 남긴다.
    Internal,
}

impl ApiError {
    pub fn status(&self) -> StatusCode {
        match self {
            Self::BadRequest(_) => StatusCode::BAD_REQUEST,
            Self::Unauthorized => StatusCode::UNAUTHORIZED,
            Self::Forbidden => StatusCode::FORBIDDEN,
            Self::NotFound => StatusCode::NOT_FOUND,
            Self::IdempotencyKeyReused => StatusCode::UNPROCESSABLE_ENTITY,
            Self::Busy | Self::Unknown => StatusCode::SERVICE_UNAVAILABLE,
            Self::Rejected(_) => StatusCode::CONFLICT,
            Self::Internal => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    /// 응답 본문과 지표에 쓰는 코드.
    pub fn code(&self) -> &'static str {
        match self {
            Self::BadRequest(_) => "BAD_REQUEST",
            Self::Unauthorized => "UNAUTHORIZED",
            Self::Forbidden => "FORBIDDEN",
            Self::NotFound => "NOT_FOUND",
            Self::IdempotencyKeyReused => "IDEMPOTENCY_KEY_REUSED",
            Self::Busy => "BUSY",
            Self::Unknown => "UNKNOWN",
            Self::Rejected(outcome) => outcome.as_str(),
            Self::Internal => "INTERNAL",
        }
    }

    fn message(&self) -> String {
        match self {
            Self::BadRequest(detail) => detail.clone(),
            Self::Unauthorized => {
                "로그인이 필요하거나 로그인 정보가 올바르지 않습니다.".to_string()
            }
            Self::Forbidden => "접근할 수 없는 대상입니다.".to_string(),
            Self::NotFound => "대상을 찾을 수 없습니다.".to_string(),
            Self::IdempotencyKeyReused => {
                "같은 요청 키로 다른 요청을 보낼 수 없습니다.".to_string()
            }
            Self::Busy => "요청이 많습니다. 잠시 후 다시 시도해 주세요.".to_string(),
            Self::Unknown => "결과를 확인하지 못했습니다. 내 예약에서 확인해 주세요.".to_string(),
            Self::Rejected(outcome) => outcome.message().to_string(),
            Self::Internal => "처리 중 오류가 발생했습니다.".to_string(),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let body = Json(json!({ "code": self.code(), "message": self.message() }));
        let mut response = (self.status(), body).into_response();
        if self == Self::Busy {
            response.headers_mut().insert(
                header::RETRY_AFTER,
                HeaderValue::from_static(BUSY_RETRY_AFTER_SEC),
            );
        }
        response
    }
}
