//! 예약·취소·내 예약 엔드포인트.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use axum::http::{Method, StatusCode};
use common::{
    app, app_with, call, get, ids, scalar_i64, seed_small, test_config, token_for,
    verify_with_events, violations,
};
use serde_json::Value;
use sqlx::MySqlPool;

fn reserve_path(round: u64, class: u64) -> String {
    format!("/api/v1/rounds/{round}/classes/{class}/reservations")
}

async fn reserve(app: &axum::Router, token: &str, class: u64, key: &str) -> (StatusCode, Value) {
    call(
        app,
        Method::POST,
        &reserve_path(ids::ROUND_1, class),
        Some(token),
        Some(key),
        None,
    )
    .await
}

async fn cancel(
    app: &axum::Router,
    token: &str,
    reservation_id: u64,
    key: &str,
) -> (StatusCode, Value) {
    let path = format!("/api/v1/reservations/{reservation_id}");
    call(app, Method::DELETE, &path, Some(token), Some(key), None).await
}

#[sqlx::test(migrations = "../../../migrations")]
async fn reserve_returns_201_then_200_on_replay(pool: MySqlPool) {
    seed_small(&pool).await;
    let app = app(pool.clone());
    let token = token_for(ids::user(2), ids::COMPLEX_1);

    let (status, first) = reserve(&app, &token, ids::A, "key-1").await;
    assert_eq!(status, StatusCode::CREATED, "{first}");
    assert_eq!(first["code"], "CONFIRMED");
    assert_eq!(first["request_id"], "key-1");
    assert!(first["reservation_id"].as_u64().is_some());

    let (status, second) = reserve(&app, &token, ids::A, "key-1").await;
    assert_eq!(status, StatusCode::OK, "{second}");
    assert_eq!(second["reservation_id"], first["reservation_id"]);
    assert_eq!(
        scalar_i64(&pool, "SELECT reserved FROM classes WHERE id = 1").await,
        1
    );
}

#[sqlx::test(migrations = "../../../migrations")]
async fn rejections_are_409_with_code(pool: MySqlPool) {
    seed_small(&pool).await;
    let app = app(pool);
    let first = token_for(ids::user(2), ids::COMPLEX_1);
    let second = token_for(ids::user(3), ids::COMPLEX_1);

    reserve(&app, &first, ids::F, "k1").await;
    let (status, json) = reserve(&app, &second, ids::F, "k2").await;
    assert_eq!(status, StatusCode::CONFLICT, "{json}");
    assert_eq!(json["code"], "SOLD_OUT");
    assert_eq!(json["message"], "마감되었습니다.");

    let (status, json) = reserve(&app, &first, ids::F, "k3").await;
    assert_eq!(status, StatusCode::CONFLICT);
    // 정원이 찬 반은 중복보다 마감을 먼저 응답한다(응답 순서 규칙).
    assert_eq!(json["code"], "SOLD_OUT");

    reserve(&app, &first, ids::A, "k4").await;
    let (status, json) = reserve(&app, &first, ids::A, "k5").await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(json["code"], "DUPLICATE");
}

#[sqlx::test(migrations = "../../../migrations")]
async fn missing_or_malformed_idempotency_key_is_400(pool: MySqlPool) {
    seed_small(&pool).await;
    let app = app(pool.clone());
    let token = token_for(ids::user(2), ids::COMPLEX_1);
    let path = reserve_path(ids::ROUND_1, ids::A);

    let (status, json) = call(&app, Method::POST, &path, Some(&token), None, None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "키 없음: {json}");
    assert_eq!(json["code"], "BAD_REQUEST");

    let too_long = "a".repeat(65);
    for bad in ["", "has space", "한글키", "semi;colon", too_long.as_str()] {
        let (status, json) = call(&app, Method::POST, &path, Some(&token), Some(bad), None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad:?}: {json}");
    }
    let longest_allowed = "a".repeat(64);
    let (status, _) = call(
        &app,
        Method::POST,
        &path,
        Some(&token),
        Some(&longest_allowed),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(
        scalar_i64(&pool, "SELECT COUNT(*) FROM reservations").await,
        1
    );
}

#[sqlx::test(migrations = "../../../migrations")]
async fn key_reuse_for_another_class_is_422(pool: MySqlPool) {
    seed_small(&pool).await;
    let app = app(pool.clone());
    let token = token_for(ids::user(2), ids::COMPLEX_1);
    reserve(&app, &token, ids::A, "key-1").await;
    let (status, json) = reserve(&app, &token, ids::C, "key-1").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{json}");
    assert_eq!(json["code"], "IDEMPOTENCY_KEY_REUSED");
    assert_eq!(
        scalar_i64(&pool, "SELECT reserved FROM classes WHERE id = 3").await,
        0
    );
}

#[sqlx::test(migrations = "../../../migrations")]
async fn class_of_another_complex_is_403(pool: MySqlPool) {
    seed_small(&pool).await;
    let app = app(pool.clone());
    let token = token_for(ids::user(2), ids::COMPLEX_1);
    let path = reserve_path(ids::ROUND_2, ids::X);
    let (status, json) = call(&app, Method::POST, &path, Some(&token), Some("k1"), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{json}");
    assert_eq!(json["code"], "FORBIDDEN");
    assert_eq!(
        scalar_i64(&pool, "SELECT COUNT(*) FROM reservations").await,
        0
    );
}

#[sqlx::test(migrations = "../../../migrations")]
async fn unknown_class_is_404(pool: MySqlPool) {
    seed_small(&pool).await;
    let app = app(pool);
    let token = token_for(ids::user(2), ids::COMPLEX_1);
    let (status, json) = call(
        &app,
        Method::POST,
        &reserve_path(ids::ROUND_1, 9999),
        Some(&token),
        Some("k1"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{json}");
    assert_eq!(json["code"], "NOT_FOUND");
}

#[sqlx::test(migrations = "../../../migrations")]
async fn non_numeric_or_overflowing_path_is_400_not_500(pool: MySqlPool) {
    seed_small(&pool).await;
    let app = app(pool);
    let token = token_for(ids::user(2), ids::COMPLEX_1);
    for path in [
        "/api/v1/rounds/abc/classes/1/reservations",
        "/api/v1/rounds/1/classes/-1/reservations",
        "/api/v1/rounds/1/classes/99999999999999999999999/reservations",
    ] {
        let (status, json) = call(&app, Method::POST, path, Some(&token), Some("k1"), None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{path}: {json}");
        assert_eq!(json["code"], "BAD_REQUEST", "{path}");
    }
    let (status, json) = call(
        &app,
        Method::DELETE,
        "/api/v1/reservations/xyz",
        Some(&token),
        Some("k1"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{json}");
}

#[sqlx::test(migrations = "../../../migrations")]
async fn cancel_returns_200_and_is_idempotent(pool: MySqlPool) {
    seed_small(&pool).await;
    let app = app(pool.clone());
    let token = token_for(ids::user(2), ids::COMPLEX_1);
    let (_, created) = reserve(&app, &token, ids::A, "r1").await;
    let id = created["reservation_id"].as_u64().unwrap();

    let (status, json) = cancel(&app, &token, id, "c1").await;
    assert_eq!(status, StatusCode::OK, "{json}");
    assert_eq!(json["code"], "CANCELLED");
    assert_eq!(json["request_id"], "c1");

    for key in ["c1", "c2"] {
        let (status, json) = cancel(&app, &token, id, key).await;
        assert_eq!(status, StatusCode::OK, "{key}: {json}");
        assert_eq!(json["code"], "CANCELLED");
    }
    assert_eq!(
        scalar_i64(&pool, "SELECT reserved FROM classes WHERE id = 1").await,
        0
    );
    assert_eq!(violations(&pool).await, Vec::<String>::new());
}

#[sqlx::test(migrations = "../../../migrations")]
async fn cannot_cancel_someone_elses_reservation_403(pool: MySqlPool) {
    seed_small(&pool).await;
    let app = app(pool.clone());
    let owner = token_for(ids::user(2), ids::COMPLEX_1);
    let other = token_for(ids::user(3), ids::COMPLEX_1);
    let (_, created) = reserve(&app, &owner, ids::A, "r1").await;
    let id = created["reservation_id"].as_u64().unwrap();

    let (status, json) = cancel(&app, &other, id, "c1").await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{json}");
    let (status, _) = cancel(&app, &owner, 9999, "c2").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(
        scalar_i64(&pool, "SELECT reserved FROM classes WHERE id = 1").await,
        1
    );
}

#[sqlx::test(migrations = "../../../migrations")]
async fn my_reservations_lists_only_confirmed(pool: MySqlPool) {
    seed_small(&pool).await;
    let app = app(pool);
    let token = token_for(ids::user(2), ids::COMPLEX_1);
    let other = token_for(ids::user(3), ids::COMPLEX_1);
    let (_, a) = reserve(&app, &token, ids::A, "r1").await;
    reserve(&app, &token, ids::C, "r2").await;
    reserve(&app, &other, ids::D, "r3").await;
    cancel(&app, &token, a["reservation_id"].as_u64().unwrap(), "c1").await;

    let (status, json) = get(&app, "/api/v1/me/reservations", Some(&token)).await;
    assert_eq!(status, StatusCode::OK);
    let list = json["reservations"].as_array().unwrap();
    assert_eq!(list.len(), 1, "{json}");
    assert_eq!(list[0]["class_id"], ids::C);
    assert_eq!(list[0]["status"], "CONFIRMED");
    assert_eq!(list[0]["course_name"], "요가");
    assert_eq!(list[0]["instructor_name"], "김 강사");
    assert_eq!(list[0]["start_block"], 72);
    assert_eq!(list[0]["block_count"], 6);
    assert_eq!(list[0]["days_mask"], 1);
}

#[sqlx::test(migrations = "../../../migrations")]
async fn reservation_endpoints_require_token(pool: MySqlPool) {
    seed_small(&pool).await;
    let app = app(pool);
    let path = reserve_path(ids::ROUND_1, ids::A);
    let (status, _) = call(&app, Method::POST, &path, None, Some("k1"), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = call(
        &app,
        Method::DELETE,
        "/api/v1/reservations/1",
        None,
        Some("k1"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrations = "../../../migrations")]
async fn outcome_counter_increments(pool: MySqlPool) {
    seed_small(&pool).await;
    let app = app(pool);
    let first = token_for(ids::user(2), ids::COMPLEX_1);
    let second = token_for(ids::user(3), ids::COMPLEX_1);
    let (_, created) = reserve(&app, &first, ids::F, "k1").await;
    reserve(&app, &first, ids::F, "k1").await; // 같은 키의 재요청
    reserve(&app, &second, ids::F, "k2").await;
    let id = created["reservation_id"].as_u64().unwrap();
    cancel(&app, &first, id, "c1").await;
    cancel(&app, &first, id, "c1").await; // 같은 키의 재요청
    cancel(&app, &second, id, "c2").await; // 남의 예약

    let (_, metrics) = get(&app, "/metrics", None).await;
    let text = metrics.as_str().unwrap();
    // 예약과 취소를 구분하고, 재요청도 센다. 그래야 종류별 합이 요청 수와 맞는다.
    for (op, outcome) in [
        ("reserve", "CONFIRMED"),
        ("reserve", "REPLAYED"),
        ("reserve", "SOLD_OUT"),
        ("cancel", "CANCELLED"),
        ("cancel", "REPLAYED"),
        ("cancel", "FORBIDDEN"),
    ] {
        let line = format!(r#"reservation_outcomes_total{{op="{op}",outcome="{outcome}"}} 1"#);
        assert!(text.contains(&line), "{op} {outcome}: {text}");
    }
    assert!(
        text.contains(r#"db_pool_acquire_duration_seconds_count{pool="default"}"#),
        "{text}"
    );
}

/// 부하 발생기가 남기는 응답 기록 한 줄과 같은 모양. 검증 도구는 `{"evt"`로 시작하는 줄만 읽으므로
/// 키 순서를 지켜 직접 쓴다(`json!`은 키를 정렬한다).
fn event_line(
    user: u64,
    class: u64,
    key: &str,
    code: &str,
    status: u16,
    reservation_id: Option<u64>,
    seq: u64,
) -> String {
    let reservation = reservation_id
        .map(|id| format!(r#","reservation_id":{id}"#))
        .unwrap_or_default();
    format!(
        r#"{{"evt":"reserve","user_id":{user},"class_id":{class},"idem_key":"{key}","code":"{code}","status":{status}{reservation},"seq":{seq},"t_ms":0,"dur_ms":0}}"#
    )
}

#[sqlx::test(migrations = "../../../migrations")]
async fn uncertain_then_replayed_is_not_a_violation(pool: MySqlPool) {
    seed_small(&pool).await;
    // 외부 응답을 연결을 쥔 채 500ms 기다리는 서버.
    let mut config = test_config();
    config.upstream_delay_ms = 500;
    config.upstream_in_tx = true;
    let app = app_with(pool.clone(), &config);
    let token = token_for(ids::user(2), ids::COMPLEX_1);

    // 사용자는 100ms만 기다리고 포기한다(응답을 받지 못함 = TIMEOUT). 서버는 처리를 이어 간다.
    let first = {
        let app = app.clone();
        let token = token.clone();
        tokio::spawn(async move { reserve(&app, &token, ids::A, "k1").await })
    };
    let waited = tokio::time::timeout(std::time::Duration::from_millis(100), first).await;
    assert!(waited.is_err(), "100ms 안에 응답하면 안 된다");

    // 결과를 모르므로 같은 키로 다시 보낸다. 이전 확정을 돌려받는다.
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    let (status, again) = reserve(&app, &token, ids::A, "k1").await;
    assert_eq!(status, StatusCode::OK, "{again}");
    assert_eq!(again["code"], "CONFIRMED");
    let reservation_id = again["reservation_id"].as_u64().unwrap();

    let lines = vec![
        event_line(ids::user(2), ids::A, "k1", "TIMEOUT", 0, None, 1),
        event_line(
            ids::user(2),
            ids::A,
            "k1",
            "CONFIRMED",
            200,
            Some(reservation_id),
            2,
        ),
    ];
    let report = verify_with_events(&pool, &lines).await;
    assert!(report.violations.is_empty(), "{:?}", report.violations);
    let client = report.client.unwrap();
    assert_eq!(client.uncertain_pairs, 0);
    assert_eq!(client.users_confirmed, 1);
}
