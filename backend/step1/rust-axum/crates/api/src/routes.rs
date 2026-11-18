//! 경로와 요청 처리기.

use std::time::{Instant, SystemTime, UNIX_EPOCH};

use axum::extract::{MatchedPath, Request, State};
use axum::http::{HeaderMap, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::json;

use crate::AppState;
use crate::auth::{self, AuthUser};

/// 부하의 종류를 알리는 요청 헤더. 평소 트래픽과 예약 폭주의 지연을 따로 보기 위해 쓴다.
const TRAFFIC_HEADER: &str = "x-traffic-kind";
/// 지표 라벨로 허용하는 값. 그 밖의 값은 `other`로 묶어 라벨 수가 늘어나지 않게 한다.
const TRAFFIC_KINDS: [&str; 3] = ["background", "browse", "reserve"];
const TRAFFIC_OTHER: &str = "other";
const ROUTE_UNMATCHED: &str = "unmatched";
const DEFAULT_POOL: &str = "default";

pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/api/v1/time", get(server_time))
        .route("/metrics", get(metrics))
        .route("/api/v1/auth/login", post(auth::login))
        .route("/api/v1/me/reservations", get(my_reservations))
        .layer(middleware::from_fn_with_state(state.clone(), track_request))
        .with_state(state)
}

fn traffic_kind(headers: &HeaderMap) -> &'static str {
    headers
        .get(TRAFFIC_HEADER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| TRAFFIC_KINDS.iter().find(|kind| **kind == value))
        .copied()
        .unwrap_or(TRAFFIC_OTHER)
}

/// 모든 요청의 건수와 응답 시간을 기록한다. 경로 라벨은 실제 경로가 아니라 경로 패턴이다.
async fn track_request(State(state): State<AppState>, request: Request, next: Next) -> Response {
    let method = request.method().as_str().to_owned();
    let route = request
        .extensions()
        .get::<MatchedPath>()
        .map(|path| path.as_str().to_owned())
        .unwrap_or_else(|| ROUTE_UNMATCHED.to_owned());
    let traffic = traffic_kind(request.headers());
    let started = Instant::now();
    let response = next.run(request).await;
    state.metrics.observe_http(
        &method,
        &route,
        response.status().as_u16(),
        traffic,
        started.elapsed(),
    );
    response
}

async fn healthz(State(state): State<AppState>) -> Response {
    let started = Instant::now();
    let acquired = state.pool.acquire().await;
    state
        .metrics
        .observe_pool_acquire(DEFAULT_POOL, started.elapsed());
    let healthy = match acquired {
        Ok(mut conn) => sqlx::query("SELECT 1").execute(&mut *conn).await.is_ok(),
        Err(_) => false,
    };
    if healthy {
        (StatusCode::OK, Json(json!({ "status": "ok" }))).into_response()
    } else {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "status": "degraded" })),
        )
            .into_response()
    }
}

async fn server_time() -> Response {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(elapsed) => {
            Json(json!({ "server_time_ms": elapsed.as_millis() as u64 })).into_response()
        }
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

async fn metrics(State(state): State<AppState>) -> Response {
    match state.metrics.render() {
        Ok(text) => text.into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

/// `GET /api/v1/me/reservations` — Task 6에서 채운다.
async fn my_reservations(_user: AuthUser) -> Response {
    Json(json!({ "reservations": [] })).into_response()
}
