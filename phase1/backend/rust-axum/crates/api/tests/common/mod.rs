//! 통합 테스트가 함께 쓰는 테스트 데이터와 요청 도우미.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::net::SocketAddr;
use std::sync::OnceLock;

use api::{AppConfig, AppState, build_router};
use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use domain::slot::Schedule;
use http_body_util::BodyExt;
use serde_json::Value;
use sqlx::MySqlPool;
use sqlx::mysql::MySqlPoolOptions;
use tower::ServiceExt;

pub const PASSWORD: &str = "test-password";
pub const JWT_SECRET: &str = "test-secret-that-is-at-least-32-bytes-long";

/// 테스트 데이터의 ID.
///
/// 단지 1 (회차 1, 상한 3): 사용자 1~30 (`c1_u1`이 관리자).
/// - 반 A(1): 정원 2, 월 10:00~11:00
/// - 반 B(2): 정원 2, 월 10:30~11:30 — A와 시간이 겹친다
/// - 반 C(3), D(4), E(5): 정원 2, 서로 겹치지 않는다
/// - 반 F(6): 정원 1, 겹치지 않는다
///
/// 단지 2 (회차 2): 사용자 101~130, 반 X(11).
pub mod ids {
    pub const COMPLEX_1: u64 = 1;
    pub const COMPLEX_2: u64 = 2;
    pub const ROUND_1: u64 = 1;
    pub const ROUND_2: u64 = 2;
    pub const A: u64 = 1;
    pub const B: u64 = 2;
    pub const C: u64 = 3;
    pub const D: u64 = 4;
    pub const E: u64 = 5;
    pub const F: u64 = 6;
    pub const X: u64 = 11;
    /// 단지 1의 n번째 사용자 ID (1..=30).
    pub const fn user(n: u64) -> u64 {
        n
    }
    /// 단지 2의 n번째 사용자 ID (1..=30).
    pub const fn user_c2(n: u64) -> u64 {
        100 + n
    }
}

const USERS_PER_COMPLEX: u64 = 30;

fn password_hash() -> &'static str {
    static HASH: OnceLock<String> = OnceLock::new();
    HASH.get_or_init(|| {
        let salt = SaltString::encode_b64(b"fixed-test-salt!").unwrap();
        Argon2::default()
            .hash_password(PASSWORD.as_bytes(), &salt)
            .unwrap()
            .to_string()
    })
}

async fn exec(pool: &MySqlPool, sql: &str) {
    sqlx::query(sql)
        .execute(pool)
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"));
}

/// 작은 테스트 데이터를 넣는다. 회차는 열려 있다.
pub async fn seed_small(pool: &MySqlPool) {
    exec(
        pool,
        "INSERT INTO complexes (id, name) VALUES (1, '단지 1'), (2, '단지 2')",
    )
    .await;
    for (complex, base) in [(1u64, 0u64), (2, 100)] {
        for n in 1..=USERS_PER_COMPLEX {
            sqlx::query(
                "INSERT INTO users (id, complex_id, login, password_hash, dong, ho, name, is_admin) \
                 VALUES (?, ?, ?, ?, '101', ?, ?, ?)",
            )
            .bind(base + n)
            .bind(complex)
            .bind(format!("c{complex}_u{n}"))
            .bind(password_hash())
            .bind((100 + n).to_string())
            .bind(format!("입주민 {n}"))
            .bind(n == 1)
            .execute(pool)
            .await
            .unwrap();
        }
    }
    exec(
        pool,
        "INSERT INTO courses (id, complex_id, name) VALUES (1, 1, '요가'), (2, 2, '수영')",
    )
    .await;
    exec(pool, "INSERT INTO instructors (id, complex_id, name) VALUES (1, 1, '김 강사'), (2, 2, '이 강사')").await;
    exec(
        pool,
        "INSERT INTO rounds (id, complex_id, target_month, open_at, close_at, max_per_user) VALUES \
         (1, 1, '2026-12', NOW(6) - INTERVAL 1 DAY, NOW(6) + INTERVAL 7 DAY, 3), \
         (2, 2, '2026-12', NOW(6) - INTERVAL 1 DAY, NOW(6) + INTERVAL 7 DAY, 3)",
    )
    .await;
    // (반, 단지, 회차, 강좌, 강사, 시작 칸, 정원). 모두 월요일, 길이 6칸(1시간).
    let classes: [(u64, u64, u64, u64, u64, u8, u32); 7] = [
        (ids::A, 1, 1, 1, 1, 60, 2),
        (ids::B, 1, 1, 1, 1, 63, 2),
        (ids::C, 1, 1, 1, 1, 72, 2),
        (ids::D, 1, 1, 1, 1, 84, 2),
        (ids::E, 1, 1, 1, 1, 96, 2),
        (ids::F, 1, 1, 1, 1, 108, 1),
        (ids::X, 2, 2, 2, 2, 60, 2),
    ];
    for (class_id, complex, round, course, instructor, start, capacity) in classes {
        sqlx::query(
            "INSERT INTO classes (id, complex_id, round_id, course_id, instructor_id, days_mask, start_block, block_count, capacity) \
             VALUES (?, ?, ?, ?, ?, 1, ?, 6, ?)",
        )
        .bind(class_id)
        .bind(complex)
        .bind(round)
        .bind(course)
        .bind(instructor)
        .bind(start)
        .bind(capacity)
        .execute(pool)
        .await
        .unwrap();
        for slot in Schedule::new(1, start, 6).unwrap().slots() {
            sqlx::query("INSERT INTO class_slots (class_id, slot_id, complex_id) VALUES (?, ?, ?)")
                .bind(class_id)
                .bind(slot.0)
                .bind(complex)
                .execute(pool)
                .await
                .unwrap();
        }
    }
    exec(pool, "INSERT INTO notices (complex_id, title, body) VALUES (1, '단지 1 공지', '본문'), (2, '단지 2 공지', '본문')").await;
}

pub fn test_config() -> AppConfig {
    AppConfig {
        addr: SocketAddr::from(([127, 0, 0, 1], 0)),
        database_url: String::new(),
        db_max_connections: 5,
        jwt_secret: JWT_SECRET.to_string(),
        token_ttl_sec: 3600,
        cors_allowed_origin: "http://localhost:3000".to_string(),
        judge_max_retries: 2,
        db_lock_wait_timeout_sec: 5,
        judge_mode: api::JudgeMode::Atomic,
        upstream_delay_ms: 0,
        upstream_in_tx: false,
        availability_mode: api::AvailabilityMode::Counter,
        db_acquire_timeout_ms: 3000,
    }
}

pub fn state(pool: MySqlPool) -> AppState {
    AppState::new(pool, &test_config()).unwrap()
}

pub fn app(pool: MySqlPool) -> Router {
    build_router(state(pool))
}

/// 설정을 바꾼 앱(판정 방식, 잔여석 조회 방식, 외부 호출 지연 등).
pub fn app_with(pool: MySqlPool, config: &AppConfig) -> Router {
    build_router(AppState::new(pool, config).unwrap())
}

/// 로그인 없이 토큰을 발급한다.
pub fn token_for(user_id: u64, complex_id: u64) -> String {
    api::TokenKeys::new(JWT_SECRET, 3600)
        .issue(user_id, complex_id, false)
        .unwrap()
}

pub fn admin_token_for(user_id: u64, complex_id: u64) -> String {
    api::TokenKeys::new(JWT_SECRET, 3600)
        .issue(user_id, complex_id, true)
        .unwrap()
}

/// 요청을 보내고 (상태 코드, JSON 본문)을 돌려준다. 본문이 JSON이 아니면 문자열 값으로 돌려준다.
pub async fn call(
    app: &Router,
    method: Method,
    path: &str,
    token: Option<&str>,
    idem_key: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut request = Request::builder().method(method).uri(path);
    if let Some(token) = token {
        request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    if let Some(key) = idem_key {
        request = request.header("Idempotency-Key", key);
    }
    let request = match body {
        Some(json) => request
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(json.to_string()))
            .unwrap(),
        None => request.body(Body::empty()).unwrap(),
    };
    send(app, request).await
}

pub async fn send(app: &Router, request: Request<Body>) -> (StatusCode, Value) {
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let text = String::from_utf8(bytes.to_vec()).unwrap();
    let json = serde_json::from_str(&text).unwrap_or(Value::String(text));
    (status, json)
}

pub async fn get(app: &Router, path: &str, token: Option<&str>) -> (StatusCode, Value) {
    call(app, Method::GET, path, token, None, None).await
}

/// 로그인해서 토큰을 얻는다.
pub async fn login(app: &Router, login: &str) -> String {
    let body = serde_json::json!({ "login": login, "password": PASSWORD });
    let (status, json) = call(
        app,
        Method::POST,
        "/api/v1/auth/login",
        None,
        None,
        Some(body),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{json}");
    json["token"].as_str().unwrap().to_string()
}

/// 테스트 DB에 붙는, 연결 수가 넉넉한 풀. `#[sqlx::test]`의 기본 풀은 연결 수가 적다.
pub async fn wide_pool(pool: &MySqlPool, max: u32) -> MySqlPool {
    MySqlPoolOptions::new()
        .max_connections(max)
        .connect_with((*pool.connect_options()).clone())
        .await
        .unwrap()
}

/// 주어진 판정 방식의 판정기. 재시도는 2번이다.
pub fn judge(pool: &MySqlPool, mode: api::JudgeMode) -> api::judge::Judge {
    api::judge::Judge::new(pool.clone(), 2).with_mode(mode)
}

/// 한 값을 읽는다.
pub async fn scalar_i64(pool: &MySqlPool, sql: &str) -> i64 {
    // 부호 없는 정수 컬럼도 같은 방식으로 읽을 수 있게 부호 있는 정수로 바꿔 읽는다.
    sqlx::query_scalar(&format!("SELECT CAST(({sql}) AS SIGNED)"))
        .fetch_one(pool)
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"))
}

/// 응답 기록 파일과 대조한 검증 결과. 기록은 임시 파일에 써서 넘기고 끝나면 지운다.
pub async fn verify_with_events(pool: &MySqlPool, lines: &[String]) -> verifier::Report {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!("events-{}-{nanos}.jsonl", std::process::id()));
    std::fs::write(&path, lines.join("\n")).unwrap();
    let report = verifier::run_checks(pool, Some(&path)).await.unwrap();
    std::fs::remove_file(&path).ok();
    report
}

/// 정합성 검증 도구의 위반 목록. 비어 있어야 정상이다.
pub async fn violations(pool: &MySqlPool) -> Vec<String> {
    verifier::run_checks(pool, None)
        .await
        .unwrap()
        .violations
        .into_iter()
        .map(|v| format!("{}: {}", v.check, v.detail))
        .collect()
}
