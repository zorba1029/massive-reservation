//! 경로와 요청 처리기.

use std::time::{Instant, SystemTime, UNIX_EPOCH};

use axum::extract::{MatchedPath, Request, State};
use axum::http::header::{AUTHORIZATION, CONTENT_TYPE};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use serde_json::json;
use tower_http::cors::{AllowOrigin, CorsLayer};

use crate::AppState;
use crate::auth;
use crate::db::DEFAULT_POOL;
use crate::handlers::{admin, background, catalog, reservations};

/// 부하의 종류를 알리는 요청 헤더. 평소 트래픽과 예약 폭주의 지연을 따로 보기 위해 쓴다.
const TRAFFIC_HEADER: &str = "x-traffic-kind";
/// 지표 라벨로 허용하는 값. 그 밖의 값은 `other`로 묶어 라벨 수가 늘어나지 않게 한다.
const TRAFFIC_KINDS: [&str; 3] = ["background", "browse", "reserve"];
const TRAFFIC_OTHER: &str = "other";
const ROUTE_UNMATCHED: &str = "unmatched";
/// 응답 시간 지표를 미리 만들어 둘 (메서드, 경로). 아래 `build_router`의 경로와 같아야 한다.
/// 빠진 경로는 첫 요청 때 지표가 생기므로 동작에는 문제가 없지만, 폭주의 첫 순간이 통계에서 빠진다.
const KNOWN_ROUTES: [(&str, &str); 15] = [
    ("GET", "/healthz"),
    ("GET", "/api/v1/time"),
    ("GET", "/metrics"),
    ("POST", "/api/v1/auth/login"),
    ("GET", "/api/v1/me/reservations"),
    ("GET", "/api/v1/rounds/current"),
    ("GET", "/api/v1/rounds/{round_id}/classes"),
    ("GET", "/api/v1/rounds/{round_id}/availability"),
    (
        "POST",
        "/api/v1/rounds/{round_id}/classes/{class_id}/reservations",
    ),
    ("DELETE", "/api/v1/reservations/{reservation_id}"),
    ("GET", "/api/v1/bg/notices"),
    ("GET", "/api/v1/bg/me"),
    ("POST", "/api/v1/bg/visits"),
    ("GET", "/api/v1/admin/rounds/{round_id}/status"),
    ("PUT", "/api/v1/admin/rounds/{round_id}/schedule"),
];

pub fn build_router(state: AppState) -> Router {
    let mut traffic_kinds = TRAFFIC_KINDS.to_vec();
    traffic_kinds.push(TRAFFIC_OTHER);
    state.metrics.preregister(&KNOWN_ROUTES, &traffic_kinds);
    Router::new()
        .route("/healthz", get(healthz))
        .route("/api/v1/time", get(server_time))
        .route("/metrics", get(metrics))
        .route("/api/v1/auth/login", post(auth::login))
        .route(
            "/api/v1/me/reservations",
            get(reservations::my_reservations),
        )
        .route("/api/v1/rounds/current", get(catalog::current_round))
        .route("/api/v1/rounds/{round_id}/classes", get(catalog::classes))
        .route(
            "/api/v1/rounds/{round_id}/availability",
            get(catalog::availability),
        )
        .route(
            "/api/v1/rounds/{round_id}/classes/{class_id}/reservations",
            post(reservations::reserve),
        )
        .route(
            "/api/v1/reservations/{reservation_id}",
            delete(reservations::cancel),
        )
        .route("/api/v1/bg/notices", get(background::notices))
        .route("/api/v1/bg/me", get(background::me))
        .route("/api/v1/bg/visits", post(background::visit))
        .route("/api/v1/admin/rounds/{round_id}/status", get(admin::status))
        .route(
            "/api/v1/admin/rounds/{round_id}/schedule",
            put(admin::set_schedule),
        )
        .layer(middleware::from_fn_with_state(state.clone(), track_request))
        .layer(cors(&state.config.cors_allowed_origin))
        .with_state(state)
}

/// 화면(브라우저)이 이 API를 직접 호출할 수 있게 한다. 설정한 주소 하나만 허용한다.
fn cors(allowed_origin: &str) -> CorsLayer {
    let layer = CorsLayer::new()
        .allow_methods([Method::GET, Method::POST, Method::PUT, Method::DELETE])
        .allow_headers([
            AUTHORIZATION,
            CONTENT_TYPE,
            HeaderName::from_static("idempotency-key"),
            HeaderName::from_static(TRAFFIC_HEADER),
        ]);
    match HeaderValue::from_str(allowed_origin) {
        // 목록으로 주면 요청의 출처가 일치할 때만 허용 헤더를 돌려준다.
        Ok(origin) => layer.allow_origin(AllowOrigin::list([origin])),
        // 주소가 헤더 값으로 쓸 수 없는 문자열이면 어떤 출처도 허용하지 않는다.
        Err(_) => layer,
    }
}

/// 지표의 메서드 라벨. 일치하는 경로가 없는 요청과 흔치 않은 메서드는 `other`로 묶어
/// 라벨 수가 늘어나지 않게 한다(메서드 이름은 요청하는 쪽이 마음대로 정할 수 있다).
const METHOD_OTHER: &str = "other";

fn method_label(method: &Method) -> &'static str {
    match *method {
        Method::GET => "GET",
        Method::POST => "POST",
        Method::PUT => "PUT",
        Method::DELETE => "DELETE",
        Method::OPTIONS => "OPTIONS",
        _ => METHOD_OTHER,
    }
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
    let matched = request
        .extensions()
        .get::<MatchedPath>()
        .map(|path| path.as_str().to_owned());
    let method = match matched {
        Some(_) => method_label(request.method()),
        None => METHOD_OTHER,
    };
    let route = matched.unwrap_or_else(|| ROUTE_UNMATCHED.to_owned());
    let traffic = traffic_kind(request.headers());
    let started = Instant::now();
    let _in_flight = state.metrics.in_flight();
    let response = next.run(request).await;
    state.metrics.observe_http(
        method,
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
    // 연결 풀의 지금 상태를 내보내기 직전에 읽는다.
    let size = state.pool.size();
    let idle = u32::try_from(state.pool.num_idle())
        .unwrap_or(u32::MAX)
        .min(size);
    state
        .metrics
        .set_pool_usage(DEFAULT_POOL, size - idle, idle);
    match state.metrics.render() {
        Ok(text) => text.into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}
