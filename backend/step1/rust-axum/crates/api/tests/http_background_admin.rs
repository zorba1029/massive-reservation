//! 평소 서비스를 대신하는 기능과 관리 기능.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use axum::http::{Method, StatusCode};
use common::{admin_token_for, app, call, get, ids, scalar_i64, seed_small, token_for};
use serde_json::json;
use sqlx::MySqlPool;

const HOUR_MS: u64 = 3_600_000;

#[sqlx::test(migrations = "../../../../common/rust/migrations")]
async fn notices_are_limited_to_my_complex(pool: MySqlPool) {
    seed_small(&pool).await;
    let app = app(pool);
    let (status, json) = get(
        &app,
        "/api/v1/bg/notices",
        Some(&token_for(ids::user(2), ids::COMPLEX_1)),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{json}");
    let notices = json["notices"].as_array().unwrap();
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0]["title"], "단지 1 공지");
    assert!(notices[0]["created_at_ms"].as_u64().unwrap() > 0);
    let (status, _) = get(&app, "/api/v1/bg/notices", None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrations = "../../../../common/rust/migrations")]
async fn bg_me_returns_my_profile(pool: MySqlPool) {
    seed_small(&pool).await;
    let app = app(pool);
    let (status, json) = get(
        &app,
        "/api/v1/bg/me",
        Some(&token_for(ids::user(2), ids::COMPLEX_1)),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{json}");
    assert_eq!(json["user_id"], 2);
    assert_eq!(json["login"], "c1_u2");
    assert_eq!(json["name"], "입주민 2");
    assert_eq!(json["dong"], "101");
    assert_eq!(json["ho"], "102");
    assert!(json.get("password_hash").is_none());
}

#[sqlx::test(migrations = "../../../../common/rust/migrations")]
async fn visit_is_recorded(pool: MySqlPool) {
    seed_small(&pool).await;
    let app = app(pool.clone());
    let token = token_for(ids::user(2), ids::COMPLEX_1);
    let (status, json) = call(
        &app,
        Method::POST,
        "/api/v1/bg/visits",
        Some(&token),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{json}");
    assert!(json["id"].as_u64().is_some());
    assert_eq!(
        scalar_i64(
            &pool,
            "SELECT COUNT(*) FROM visits WHERE user_id = 2 AND complex_id = 1"
        )
        .await,
        1
    );
}

#[sqlx::test(migrations = "../../../../common/rust/migrations")]
async fn status_requires_admin(pool: MySqlPool) {
    seed_small(&pool).await;
    let app = app(pool);
    let path = "/api/v1/admin/rounds/1/status";
    let (status, json) = get(&app, path, Some(&token_for(ids::user(2), ids::COMPLEX_1))).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{json}");

    let admin = admin_token_for(ids::user(1), ids::COMPLEX_1);
    let reserve = "/api/v1/rounds/1/classes/1/reservations";
    call(
        &app,
        Method::POST,
        reserve,
        Some(&token_for(ids::user(2), ids::COMPLEX_1)),
        Some("k1"),
        None,
    )
    .await;
    let (status, json) = get(&app, path, Some(&admin)).await;
    assert_eq!(status, StatusCode::OK, "{json}");
    assert_eq!(json["round_id"], 1);
    let classes = json["classes"].as_array().unwrap();
    assert_eq!(classes.len(), 6);
    assert_eq!(classes[0]["class_id"], ids::A);
    assert_eq!(classes[0]["capacity"], 2);
    assert_eq!(classes[0]["reserved"], 1);
    assert_eq!(classes[0]["course_name"], "요가");
}

#[sqlx::test(migrations = "../../../../common/rust/migrations")]
async fn status_of_another_complex_is_403(pool: MySqlPool) {
    seed_small(&pool).await;
    let app = app(pool);
    let admin = admin_token_for(ids::user(1), ids::COMPLEX_1);
    let (status, _) = get(&app, "/api/v1/admin/rounds/2/status", Some(&admin)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let body = json!({ "open_at_ms": 1_000_000_000_000u64, "close_at_ms": 2_000_000_000_000u64 });
    let (status, _) = call(
        &app,
        Method::PUT,
        "/api/v1/admin/rounds/2/schedule",
        Some(&admin),
        None,
        Some(body),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[sqlx::test(migrations = "../../../../common/rust/migrations")]
async fn schedule_change_takes_effect_on_judging(pool: MySqlPool) {
    seed_small(&pool).await;
    let app = app(pool);
    let admin = admin_token_for(ids::user(1), ids::COMPLEX_1);
    let user = token_for(ids::user(2), ids::COMPLEX_1);
    let (_, round) = get(&app, "/api/v1/rounds/current", Some(&user)).await;
    let now = round["server_time_ms"].as_u64().unwrap();
    let schedule = "/api/v1/admin/rounds/1/schedule";
    let reserve = "/api/v1/rounds/1/classes/1/reservations";

    // 오픈을 한 시간 뒤로 미룬다.
    let later = json!({ "open_at_ms": now + HOUR_MS, "close_at_ms": now + 2 * HOUR_MS });
    let (status, json) = call(&app, Method::PUT, schedule, Some(&admin), None, Some(later)).await;
    assert_eq!(status, StatusCode::OK, "{json}");
    let (_, round) = get(&app, "/api/v1/rounds/current", Some(&user)).await;
    assert_eq!(round["open_at_ms"], now + HOUR_MS);
    let (status, json) = call(&app, Method::POST, reserve, Some(&user), Some("k1"), None).await;
    assert_eq!(status, StatusCode::CONFLICT, "{json}");
    assert_eq!(json["code"], "NOT_OPEN");

    // 지금 오픈한다.
    let open_now = json!({ "open_at_ms": now - 1000, "close_at_ms": now + HOUR_MS });
    call(
        &app,
        Method::PUT,
        schedule,
        Some(&admin),
        None,
        Some(open_now),
    )
    .await;
    let (status, json) = call(&app, Method::POST, reserve, Some(&user), Some("k2"), None).await;
    assert_eq!(status, StatusCode::CREATED, "{json}");
}

#[sqlx::test(migrations = "../../../../common/rust/migrations")]
async fn schedule_rejects_bad_input_and_non_admin(pool: MySqlPool) {
    seed_small(&pool).await;
    let app = app(pool.clone());
    let admin = admin_token_for(ids::user(1), ids::COMPLEX_1);
    let schedule = "/api/v1/admin/rounds/1/schedule";
    let before = scalar_i64(
        &pool,
        "SELECT UNIX_TIMESTAMP(open_at) FROM rounds WHERE id = 1",
    )
    .await;

    let backwards =
        json!({ "open_at_ms": 2_000_000_000_000u64, "close_at_ms": 1_000_000_000_000u64 });
    let (status, json) = call(
        &app,
        Method::PUT,
        schedule,
        Some(&admin),
        None,
        Some(backwards),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{json}");
    let (status, _) = call(
        &app,
        Method::PUT,
        schedule,
        Some(&admin),
        None,
        Some(json!({ "open_at_ms": 1 })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let ok = json!({ "open_at_ms": 1_000_000_000_000u64, "close_at_ms": 2_000_000_000_000u64 });
    let user = token_for(ids::user(2), ids::COMPLEX_1);
    let (status, _) = call(&app, Method::PUT, schedule, Some(&user), None, Some(ok)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    assert_eq!(
        scalar_i64(
            &pool,
            "SELECT UNIX_TIMESTAMP(open_at) FROM rounds WHERE id = 1"
        )
        .await,
        before
    );
}

#[sqlx::test(migrations = "../../../../common/rust/migrations")]
async fn schedule_rejects_times_out_of_range(pool: MySqlPool) {
    seed_small(&pool).await;
    let app = app(pool);
    let admin = admin_token_for(ids::user(1), ids::COMPLEX_1);
    // DB가 표현할 수 없는 먼 미래. 500이 아니라 400이어야 한다.
    let body = json!({ "open_at_ms": 100_000_000_000_000_000u64, "close_at_ms": 100_000_000_000_000_001u64 });
    let (status, json) = call(
        &app,
        Method::PUT,
        "/api/v1/admin/rounds/1/schedule",
        Some(&admin),
        None,
        Some(body),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{json}");
}
