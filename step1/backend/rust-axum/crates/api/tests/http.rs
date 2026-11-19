//! API 뼈대의 HTTP 동작: 상태 확인, 서버 시각, 지표.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::{SystemTime, UNIX_EPOCH};

mod common;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::app;
use http_body_util::BodyExt;
use sqlx::MySqlPool;
use tower::ServiceExt;

async fn send(app: &Router, request: Request<Body>) -> (StatusCode, String) {
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8(bytes.to_vec()).unwrap())
}

async fn get(app: &Router, path: &str) -> (StatusCode, String) {
    send(
        app,
        Request::builder().uri(path).body(Body::empty()).unwrap(),
    )
    .await
}

#[sqlx::test(migrations = "../../../migrations")]
async fn healthz_ok(pool: MySqlPool) {
    let app = app(pool);
    let (status, body) = get(&app, "/healthz").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, r#"{"status":"ok"}"#);
}

#[sqlx::test(migrations = "../../../migrations")]
async fn time_is_close_to_now(pool: MySqlPool) {
    let app = app(pool);
    let (status, body) = get(&app, "/api/v1/time").await;
    assert_eq!(status, StatusCode::OK);
    let json: serde_json::Value = serde_json::from_str(&body).unwrap();
    let server_ms = json["server_time_ms"].as_u64().unwrap();
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    assert!(
        now_ms.abs_diff(server_ms) < 1000,
        "server {server_ms}, now {now_ms}"
    );
}

#[sqlx::test(migrations = "../../../migrations")]
async fn metrics_exposes_request_counter(pool: MySqlPool) {
    let app = app(pool);
    get(&app, "/healthz").await;
    let (status, body) = get(&app, "/metrics").await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        body.contains(
            r#"http_requests_total{method="GET",route="/healthz",status="200",traffic="other"} 1"#
        ),
        "{body}"
    );
    assert!(
        body.contains("http_request_duration_seconds_bucket"),
        "{body}"
    );
    // 부하 테스트가 판정하는 기준(0.2초, 0.5초 등)을 지표에서도 구분할 수 있어야 한다.
    for edge in ["0.05", "0.2", "0.5", "1", "2"] {
        assert!(
            body.contains(&format!(r#"le="{edge}""#)),
            "le={edge}: {body}"
        );
    }
    assert!(
        body.contains(r#"db_pool_acquire_duration_seconds_count{pool="default"} 1"#),
        "{body}"
    );
}

#[sqlx::test(migrations = "../../../migrations")]
async fn unknown_path_uses_unmatched_label(pool: MySqlPool) {
    let app = app(pool);
    let (status, _) = get(&app, "/nope/123").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, body) = get(&app, "/metrics").await;
    assert!(body.contains(r#"route="unmatched""#), "{body}");
    assert!(!body.contains("/nope/123"), "{body}");
}

#[sqlx::test(migrations = "../../../migrations")]
async fn traffic_label_comes_from_header_and_unknown_values_become_other(pool: MySqlPool) {
    let app = app(pool);
    for kind in ["background", "browse", "reserve", "made-up-value"] {
        let request = Request::builder()
            .uri("/api/v1/time")
            .header("X-Traffic-Kind", kind)
            .body(Body::empty())
            .unwrap();
        send(&app, request).await;
    }
    let (_, body) = get(&app, "/metrics").await;
    for kind in ["background", "browse", "reserve", "other"] {
        let line = format!(
            r#"http_requests_total{{method="GET",route="/api/v1/time",status="200",traffic="{kind}"}} 1"#
        );
        assert!(body.contains(&line), "{kind}: {body}");
    }
    assert!(!body.contains("made-up-value"), "{body}");
}

#[sqlx::test(migrations = "../../../migrations")]
async fn healthz_degraded_when_db_down(pool: MySqlPool) {
    let app = app(pool.clone());
    pool.close().await;
    let (status, body) = get(&app, "/healthz").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body, r#"{"status":"degraded"}"#);
}

/// 흔치 않은 메서드는 경로가 일치해도 `other`로 묶는다. 메서드 라벨의 종류가 늘어나지 않게 한다.
#[sqlx::test(migrations = "../../../migrations")]
async fn unusual_method_on_a_known_route_uses_other(pool: MySqlPool) {
    let app = app(pool);
    let request = Request::builder()
        .method("PROPFIND")
        .uri("/healthz")
        .body(Body::empty())
        .unwrap();
    send(&app, request).await;
    let (_, body) = get(&app, "/metrics").await;
    assert!(!body.contains("PROPFIND"), "{body}");
    assert!(
        body.lines()
            .any(|line| line.contains(r#"method="other""#) && line.contains(r#"route="/healthz""#)),
        "{body}"
    );
}
