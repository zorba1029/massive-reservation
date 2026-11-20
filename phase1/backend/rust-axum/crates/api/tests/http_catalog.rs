//! 조회 엔드포인트: 현재 회차, 반 목록, 잔여석. 그리고 CORS.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use common::{app, app_with, call, get, ids, seed_small, test_config, token_for};
use sqlx::MySqlPool;
use tower::ServiceExt;

#[sqlx::test(migrations = "../../../migrations")]
async fn current_round_belongs_to_my_complex(pool: MySqlPool) {
    seed_small(&pool).await;
    let app = app(pool);
    let (status, json) = get(
        &app,
        "/api/v1/rounds/current",
        Some(&token_for(ids::user(2), ids::COMPLEX_1)),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{json}");
    assert_eq!(json["round_id"], ids::ROUND_1);
    assert_eq!(json["target_month"], "2026-12");
    assert_eq!(json["max_per_user"], 3);
    let open = json["open_at_ms"].as_u64().unwrap();
    let close = json["close_at_ms"].as_u64().unwrap();
    let now = json["server_time_ms"].as_u64().unwrap();
    assert!(
        open < now && now < close,
        "open {open}, now {now}, close {close}"
    );

    let (_, other) = get(
        &app,
        "/api/v1/rounds/current",
        Some(&token_for(ids::user_c2(2), ids::COMPLEX_2)),
    )
    .await;
    assert_eq!(other["round_id"], ids::ROUND_2);
}

#[sqlx::test(migrations = "../../../migrations")]
async fn classes_lists_my_complex_only(pool: MySqlPool) {
    seed_small(&pool).await;
    let app = app(pool);
    let (status, json) = get(
        &app,
        "/api/v1/rounds/1/classes",
        Some(&token_for(ids::user(2), ids::COMPLEX_1)),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{json}");
    let classes = json["classes"].as_array().unwrap();
    let class_ids: Vec<u64> = classes
        .iter()
        .map(|c| c["class_id"].as_u64().unwrap())
        .collect();
    assert_eq!(
        class_ids,
        vec![ids::A, ids::B, ids::C, ids::D, ids::E, ids::F]
    );
    assert_eq!(classes[0]["course_name"], "요가");
    assert_eq!(classes[0]["instructor_name"], "김 강사");
    assert_eq!(classes[0]["days_mask"], 1);
    assert_eq!(classes[0]["start_block"], 60);
    assert_eq!(classes[0]["block_count"], 6);
    assert_eq!(classes[0]["capacity"], 2);
}

#[sqlx::test(migrations = "../../../migrations")]
async fn round_of_another_complex_is_403(pool: MySqlPool) {
    seed_small(&pool).await;
    let app = app(pool);
    let token = token_for(ids::user(2), ids::COMPLEX_1);
    for path in ["/api/v1/rounds/2/classes", "/api/v1/rounds/2/availability"] {
        let (status, json) = get(&app, path, Some(&token)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}: {json}");
    }
    let (status, _) = get(&app, "/api/v1/rounds/9999/classes", Some(&token)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = get(&app, "/api/v1/rounds/1/classes", None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrations = "../../../migrations")]
async fn availability_reflects_reservations(pool: MySqlPool) {
    seed_small(&pool).await;
    let app = app(pool);
    let token = token_for(ids::user(2), ids::COMPLEX_1);
    let path = "/api/v1/rounds/1/classes/1/reservations";
    call(&app, Method::POST, path, Some(&token), Some("k1"), None).await;

    let (status, json) = get(&app, "/api/v1/rounds/1/availability", Some(&token)).await;
    assert_eq!(status, StatusCode::OK, "{json}");
    assert!(json["as_of_ms"].as_u64().unwrap() > 0);
    let classes = json["classes"].as_array().unwrap();
    assert_eq!(classes.len(), 6);
    assert_eq!(classes[0]["class_id"], ids::A);
    assert_eq!(classes[0]["remaining"], 1);
    assert_eq!(classes[5]["class_id"], ids::F);
    assert_eq!(classes[5]["remaining"], 1);
}

#[sqlx::test(migrations = "../../../migrations")]
async fn cors_preflight_allows_configured_origin_only(pool: MySqlPool) {
    seed_small(&pool).await;
    let app = app(pool);
    let preflight = |origin: &'static str| {
        Request::builder()
            .method(Method::OPTIONS)
            .uri("/api/v1/rounds/1/classes/1/reservations")
            .header(header::ORIGIN, origin)
            .header(header::ACCESS_CONTROL_REQUEST_METHOD, "POST")
            .header(
                header::ACCESS_CONTROL_REQUEST_HEADERS,
                "authorization,idempotency-key,x-traffic-kind",
            )
            .body(Body::empty())
            .unwrap()
    };

    let allowed = app
        .clone()
        .oneshot(preflight("http://localhost:3000"))
        .await
        .unwrap();
    assert!(allowed.status().is_success(), "{}", allowed.status());
    assert_eq!(
        allowed
            .headers()
            .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
            .unwrap(),
        "http://localhost:3000"
    );
    let headers = allowed
        .headers()
        .get(header::ACCESS_CONTROL_ALLOW_HEADERS)
        .unwrap()
        .to_str()
        .unwrap()
        .to_lowercase();
    for name in [
        "authorization",
        "idempotency-key",
        "x-traffic-kind",
        "content-type",
    ] {
        assert!(headers.contains(name), "{name}: {headers}");
    }

    let denied = app
        .clone()
        .oneshot(preflight("http://evil.example"))
        .await
        .unwrap();
    assert!(
        denied
            .headers()
            .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
            .is_none()
    );
}

#[sqlx::test(migrations = "../../../migrations")]
async fn unmatched_route_uses_other_as_method_label(pool: MySqlPool) {
    seed_small(&pool).await;
    let app = app(pool);
    let request = Request::builder()
        .method("PROPFIND")
        .uri("/nope")
        .body(Body::empty())
        .unwrap();
    app.clone().oneshot(request).await.unwrap();
    let (_, metrics) = get(&app, "/metrics", None).await;
    let text = metrics.as_str().unwrap();
    assert!(
        text.contains(r#"method="other",route="unmatched""#),
        "{text}"
    );
    assert!(!text.contains("PROPFIND"), "{text}");
}

#[sqlx::test(migrations = "../../../migrations")]
async fn exhausted_pool_on_a_read_path_is_busy_not_500(pool: MySqlPool) {
    seed_small(&pool).await;
    let app = app(pool.clone());
    let token = token_for(ids::user(2), ids::COMPLEX_1);
    // 연결을 얻지 못하는 상황. 조회도 판정과 같은 응답(BUSY)을 줘야 부하 테스트에서 구분된다.
    pool.close().await;
    for path in [
        "/api/v1/rounds/1/availability",
        "/api/v1/rounds/current",
        "/api/v1/me/reservations",
    ] {
        let request = Request::builder()
            .uri(path)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(
            response.status(),
            axum::http::StatusCode::SERVICE_UNAVAILABLE,
            "{path}"
        );
        assert_eq!(
            response.headers().get(header::RETRY_AFTER).unwrap(),
            "1",
            "{path}"
        );
    }
}

/// 조회 경로도 연결을 얻으며 기다린 시간을 지표로 남긴다(연결 풀이 조회 때문에 마르는지 보기 위함).
#[sqlx::test(migrations = "../../../migrations")]
async fn read_paths_record_pool_wait(pool: MySqlPool) {
    seed_small(&pool).await;
    let app = app(pool);
    let token = token_for(ids::user(2), ids::COMPLEX_1);
    for _ in 0..3 {
        let (status, json) = get(&app, "/api/v1/rounds/1/availability", Some(&token)).await;
        assert_eq!(status, StatusCode::OK, "{json}");
    }
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/metrics")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    let body = String::from_utf8(bytes.to_vec()).unwrap();
    let count: u64 = body
        .lines()
        .find(|line| line.starts_with(r#"db_pool_acquire_duration_seconds_count{pool="default"}"#))
        .and_then(|line| line.rsplit(' ').next())
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    assert!(count >= 3, "연결 대기 기록 {count}건\n{body}");
}

#[sqlx::test(migrations = "../../../migrations")]
async fn per_class_availability_matches_the_counter(pool: MySqlPool) {
    seed_small(&pool).await;
    let counter = app(pool.clone());
    let mut per_class_config = test_config();
    per_class_config.availability_mode = api::AvailabilityMode::PerClass;
    let per_class = app_with(pool, &per_class_config);

    // 예약 몇 건과 취소 한 건.
    let path = |class: u64| format!("/api/v1/rounds/1/classes/{class}/reservations");
    let mut first_id = None;
    for (user, class) in [(2, ids::A), (3, ids::A), (2, ids::C), (4, ids::F)] {
        let token = token_for(ids::user(user), ids::COMPLEX_1);
        let key = format!("k-{user}-{class}");
        let (status, json) = call(
            &counter,
            Method::POST,
            &path(class),
            Some(&token),
            Some(&key),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{json}");
        first_id.get_or_insert(json["reservation_id"].as_u64().unwrap());
    }
    let token = token_for(ids::user(2), ids::COMPLEX_1);
    let cancel = format!("/api/v1/reservations/{}", first_id.unwrap());
    let (status, json) = call(
        &counter,
        Method::DELETE,
        &cancel,
        Some(&token),
        Some("c1"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{json}");

    let (status, by_counter) = get(&counter, "/api/v1/rounds/1/availability", Some(&token)).await;
    assert_eq!(status, StatusCode::OK, "{by_counter}");
    let (status, by_class) = get(&per_class, "/api/v1/rounds/1/availability", Some(&token)).await;
    assert_eq!(status, StatusCode::OK, "{by_class}");
    assert_eq!(by_class["classes"], by_counter["classes"]);
    // 취소가 반영됐다: A는 정원 2에 확정 1(사용자 3)이다.
    assert_eq!(by_class["classes"][0]["remaining"], 1);
    assert!(by_class["as_of_ms"].as_u64().unwrap() > 0);
}
