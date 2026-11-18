//! 로그인과 토큰 인증.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use axum::http::{Method, StatusCode};
use common::{JWT_SECRET, PASSWORD, app, call, get, login, seed_small};
use serde_json::json;
use sqlx::MySqlPool;

#[sqlx::test(migrations = "../../../../common/rust/migrations")]
async fn login_returns_token_and_identity(pool: MySqlPool) {
    seed_small(&pool).await;
    let app = app(pool);
    let body = json!({ "login": "c1_u2", "password": PASSWORD });
    let (status, json) = call(
        &app,
        Method::POST,
        "/api/v1/auth/login",
        None,
        None,
        Some(body),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{json}");
    assert!(!json["token"].as_str().unwrap().is_empty());
    assert_eq!(json["user_id"], 2);
    assert_eq!(json["complex_id"], 1);
    assert_eq!(json["is_admin"], false);
    assert_eq!(json["name"], "입주민 2");
}

#[sqlx::test(migrations = "../../../../common/rust/migrations")]
async fn first_user_is_admin(pool: MySqlPool) {
    seed_small(&pool).await;
    let app = app(pool);
    let body = json!({ "login": "c1_u1", "password": PASSWORD });
    let (_, json) = call(
        &app,
        Method::POST,
        "/api/v1/auth/login",
        None,
        None,
        Some(body),
    )
    .await;
    assert_eq!(json["is_admin"], true);
}

#[sqlx::test(migrations = "../../../../common/rust/migrations")]
async fn wrong_password_and_unknown_user_get_the_same_401(pool: MySqlPool) {
    seed_small(&pool).await;
    let app = app(pool);
    let wrong = json!({ "login": "c1_u2", "password": "wrong" });
    let unknown = json!({ "login": "nobody", "password": PASSWORD });
    let first = call(
        &app,
        Method::POST,
        "/api/v1/auth/login",
        None,
        None,
        Some(wrong),
    )
    .await;
    let second = call(
        &app,
        Method::POST,
        "/api/v1/auth/login",
        None,
        None,
        Some(unknown),
    )
    .await;
    assert_eq!(first.0, StatusCode::UNAUTHORIZED);
    assert_eq!(first, second);
    assert_eq!(first.1["code"], "UNAUTHORIZED");
}

#[sqlx::test(migrations = "../../../../common/rust/migrations")]
async fn malformed_login_body_is_400(pool: MySqlPool) {
    seed_small(&pool).await;
    let app = app(pool);
    let (status, json) = call(
        &app,
        Method::POST,
        "/api/v1/auth/login",
        None,
        None,
        Some(json!({ "login": "c1_u2" })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{json}");
    assert_eq!(json["code"], "BAD_REQUEST");
}

#[sqlx::test(migrations = "../../../../common/rust/migrations")]
async fn protected_route_requires_token(pool: MySqlPool) {
    seed_small(&pool).await;
    let app = app(pool);
    let (status, json) = get(&app, "/api/v1/me/reservations", None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(json["code"], "UNAUTHORIZED");

    let token = login(&app, "c1_u2").await;
    let (status, _) = get(&app, "/api/v1/me/reservations", Some(&token)).await;
    assert_eq!(status, StatusCode::OK);
}

#[sqlx::test(migrations = "../../../../common/rust/migrations")]
async fn tampered_token_is_rejected(pool: MySqlPool) {
    seed_small(&pool).await;
    let app = app(pool);
    let token = login(&app, "c1_u2").await;
    // 다른 비밀 키로 서명한, 단지만 바꾼 토큰.
    let forged = api::TokenKeys::new("another-secret-that-is-also-32-bytes-long!!", 3600)
        .issue(2, 2, true)
        .unwrap();
    assert_ne!(token, forged);
    let (status, _) = get(&app, "/api/v1/me/reservations", Some(&forged)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    // 서명은 그대로 두고 페이로드만 바꾼 토큰.
    let mut parts: Vec<&str> = token.split('.').collect();
    let other = api::TokenKeys::new(JWT_SECRET, 3600)
        .issue(2, 2, true)
        .unwrap();
    let other_payload = other.split('.').nth(1).unwrap().to_string();
    parts[1] = &other_payload;
    let (status, _) = get(&app, "/api/v1/me/reservations", Some(&parts.join("."))).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrations = "../../../../common/rust/migrations")]
async fn expired_token_is_rejected(pool: MySqlPool) {
    seed_small(&pool).await;
    let app = app(pool);
    let expired = api::TokenKeys::new(JWT_SECRET, 3600)
        .issue_expiring_at(2, 1, false, 1_000_000_000)
        .unwrap();
    let (status, _) = get(&app, "/api/v1/me/reservations", Some(&expired)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrations = "../../../../common/rust/migrations")]
async fn many_concurrent_logins_all_succeed(pool: MySqlPool) {
    seed_small(&pool).await;
    let app = app(pool);
    let mut set = tokio::task::JoinSet::new();
    for n in 1..=24 {
        let app = app.clone();
        set.spawn(async move { login(&app, &format!("c1_u{n}")).await });
    }
    let mut tokens = 0;
    while let Some(joined) = set.join_next().await {
        assert!(!joined.unwrap().is_empty());
        tokens += 1;
    }
    assert_eq!(tokens, 24);
}

#[sqlx::test(migrations = "../../../../common/rust/migrations")]
async fn unsigned_and_non_expiring_tokens_are_rejected(pool: MySqlPool) {
    seed_small(&pool).await;
    let app = app(pool);
    // {"alg":"none","typ":"JWT"} . {"sub":2,"cid":1,"adm":true,"exp":9999999999} . (서명 없음)
    let unsigned = "eyJhbGciOiJub25lIiwidHlwIjoiSldUIn0.eyJzdWIiOjIsImNpZCI6MSwiYWRtIjp0cnVlLCJleHAiOjk5OTk5OTk5OTl9.";
    let (status, _) = get(&app, "/api/v1/me/reservations", Some(unsigned)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    for garbage in ["", "abc", "a.b.c", "Bearer x"] {
        let (status, _) = get(&app, "/api/v1/me/reservations", Some(garbage)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{garbage:?}");
    }
}
