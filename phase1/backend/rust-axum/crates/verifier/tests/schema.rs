//! DB 최종 방어선(유일 제약, CHECK 제약)이 실제로 거절하는지 확인한다.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use sqlx::MySqlPool;
use sqlx::mysql::MySqlDatabaseError;

const DUPLICATE: u16 = 1062;
const CHECK_VIOLATED: u16 = 3819;

fn mysql_errno(err: sqlx::Error) -> u16 {
    err.as_database_error()
        .expect("DB 오류여야 한다")
        .downcast_ref::<MySqlDatabaseError>()
        .number()
}

/// 단지 1개, 회차 1개, 강좌·강사 1개씩, 정원 15인 반 1개를 넣고 반 ID를 돌려준다.
async fn base(pool: &MySqlPool) -> u64 {
    sqlx::query("INSERT INTO complexes (id, name) VALUES (1, 'c1')")
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO courses (id, complex_id, name) VALUES (1, 1, 'yoga')")
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO instructors (id, complex_id, name) VALUES (1, 1, 'kim')")
        .execute(pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO rounds (id, complex_id, target_month, open_at, close_at, max_per_user) \
         VALUES (1, 1, '2026-12', '2026-11-24 00:00:00', '2026-11-30 00:00:00', 3)",
    )
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO classes (id, complex_id, round_id, course_id, instructor_id, days_mask, start_block, block_count, capacity) \
         VALUES (1, 1, 1, 1, 1, 1, 60, 6, 15)",
    )
    .execute(pool)
    .await
    .unwrap();
    1
}

async fn insert_reservation(
    pool: &MySqlPool,
    class_id: u64,
    user_id: u64,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO reservations (complex_id, round_id, class_id, user_id, status, last_event_id) \
         VALUES (1, 1, ?, ?, 'CONFIRMED', UUID_TO_BIN(UUID()))",
    )
    .bind(class_id)
    .bind(user_id)
    .execute(pool)
    .await
    .map(|_| ())
}

async fn insert_event(
    pool: &MySqlPool,
    event_id: [u8; 16],
    user_id: u64,
    idem_key: Option<&str>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO reservation_events (complex_id, round_id, class_id, user_id, event_id, kind, idem_key) \
         VALUES (1, 1, 1, ?, ?, 'CONFIRMED', ?)",
    )
    .bind(user_id)
    .bind(&event_id[..])
    .bind(idem_key)
    .execute(pool)
    .await
    .map(|_| ())
}

#[sqlx::test(migrations = "../../../migrations")]
async fn duplicate_reservation_is_rejected(pool: MySqlPool) {
    let class_id = base(&pool).await;
    insert_reservation(&pool, class_id, 7).await.unwrap();
    let err = insert_reservation(&pool, class_id, 7).await.unwrap_err();
    assert_eq!(mysql_errno(err), DUPLICATE);
}

#[sqlx::test(migrations = "../../../migrations")]
async fn duplicate_event_id_is_rejected(pool: MySqlPool) {
    base(&pool).await;
    insert_event(&pool, [1; 16], 7, None).await.unwrap();
    let err = insert_event(&pool, [1; 16], 8, None).await.unwrap_err();
    assert_eq!(mysql_errno(err), DUPLICATE);
}

#[sqlx::test(migrations = "../../../migrations")]
async fn duplicate_idem_key_is_rejected(pool: MySqlPool) {
    base(&pool).await;
    insert_event(&pool, [1; 16], 7, Some("k1")).await.unwrap();
    let err = insert_event(&pool, [2; 16], 7, Some("k1"))
        .await
        .unwrap_err();
    assert_eq!(mysql_errno(err), DUPLICATE);
}

#[sqlx::test(migrations = "../../../migrations")]
async fn null_idem_key_is_allowed_many_times(pool: MySqlPool) {
    base(&pool).await;
    insert_event(&pool, [1; 16], 7, None).await.unwrap();
    insert_event(&pool, [2; 16], 7, None).await.unwrap();
}

#[sqlx::test(migrations = "../../../migrations")]
async fn overlapping_user_slot_is_rejected(pool: MySqlPool) {
    base(&pool).await;
    let insert = "INSERT INTO user_slots (round_id, user_id, slot_id, complex_id, class_id) VALUES (1, 7, 60, 1, ?)";
    sqlx::query(insert).bind(1u64).execute(&pool).await.unwrap();
    let err = sqlx::query(insert)
        .bind(2u64)
        .execute(&pool)
        .await
        .unwrap_err();
    assert_eq!(mysql_errno(err), DUPLICATE);
}

#[sqlx::test(migrations = "../../../migrations")]
async fn reserved_cannot_exceed_capacity(pool: MySqlPool) {
    let class_id = base(&pool).await;
    let err = sqlx::query("UPDATE classes SET reserved = 16 WHERE id = ?")
        .bind(class_id)
        .execute(&pool)
        .await
        .unwrap_err();
    assert_eq!(mysql_errno(err), CHECK_VIOLATED);
}

#[sqlx::test(migrations = "../../../migrations")]
async fn quota_cannot_exceed_max(pool: MySqlPool) {
    base(&pool).await;
    sqlx::query(
        "INSERT INTO user_round_quota (round_id, user_id, complex_id, reserved_count, max_count) VALUES (1, 7, 1, 3, 3)",
    )
    .execute(&pool)
    .await
    .unwrap();
    let err = sqlx::query(
        "UPDATE user_round_quota SET reserved_count = 4 WHERE round_id = 1 AND user_id = 7",
    )
    .execute(&pool)
    .await
    .unwrap_err();
    assert_eq!(mysql_errno(err), CHECK_VIOLATED);
}

#[sqlx::test(migrations = "../../../migrations")]
async fn every_table_has_complex_id(pool: MySqlPool) {
    let without: Vec<String> = sqlx::query_scalar(
        "SELECT CAST(t.table_name AS CHAR) FROM information_schema.tables t \
         WHERE t.table_schema = DATABASE() AND t.table_type = 'BASE TABLE' \
           AND NOT EXISTS (SELECT 1 FROM information_schema.columns c \
                           WHERE c.table_schema = t.table_schema AND c.table_name = t.table_name \
                             AND c.column_name = 'complex_id') \
         ORDER BY 1",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        without,
        vec!["_sqlx_migrations".to_string(), "complexes".to_string()]
    );
}

#[sqlx::test(migrations = "../../../migrations")]
async fn class_past_midnight_is_rejected(pool: MySqlPool) {
    base(&pool).await;
    let err = sqlx::query(
        "INSERT INTO classes (complex_id, round_id, course_id, instructor_id, days_mask, start_block, block_count, capacity) \
         VALUES (1, 1, 1, 1, 1, 143, 2, 15)",
    )
    .execute(&pool)
    .await
    .unwrap_err();
    assert_eq!(mysql_errno(err), CHECK_VIOLATED);
}

#[sqlx::test(migrations = "../../../migrations")]
async fn round_closing_before_open_is_rejected(pool: MySqlPool) {
    base(&pool).await;
    let err = sqlx::query(
        "INSERT INTO rounds (complex_id, target_month, open_at, close_at, max_per_user) \
         VALUES (1, '2027-01', '2026-12-24 00:00:00', '2026-12-23 00:00:00', 3)",
    )
    .execute(&pool)
    .await
    .unwrap_err();
    assert_eq!(mysql_errno(err), CHECK_VIOLATED);
}

/// 테이블의 기본 문자 집합과 정렬. 서버 설정에 기대지 않도록 테이블마다 명시한다.
const TABLE_COLLATION: &str = "utf8mb4_0900_ai_ci";

#[sqlx::test(migrations = "../../../migrations")]
async fn every_table_declares_utf8mb4_0900_ai_ci(pool: MySqlPool) {
    let others: Vec<(String, String)> = sqlx::query_as(
        "SELECT CAST(table_name AS CHAR), CAST(table_collation AS CHAR) FROM information_schema.tables \
         WHERE table_schema = DATABASE() AND table_type = 'BASE TABLE' \
           AND table_name <> '_sqlx_migrations' AND table_collation <> ? ORDER BY 1",
    )
    .bind(TABLE_COLLATION)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(others, Vec::<(String, String)>::new());
}

#[sqlx::test(migrations = "../../../migrations")]
async fn only_the_idempotency_key_column_uses_a_case_sensitive_collation(pool: MySqlPool) {
    // 문자 컬럼은 모두 테이블 기본값을 따르고, 멱등 키만 대소문자를 구분하는 정렬을 쓴다.
    let exceptions: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT CAST(table_name AS CHAR), CAST(column_name AS CHAR), CAST(collation_name AS CHAR) \
         FROM information_schema.columns \
         WHERE table_schema = DATABASE() AND table_name <> '_sqlx_migrations' \
           AND collation_name IS NOT NULL AND collation_name <> ? ORDER BY 1, 2",
    )
    .bind(TABLE_COLLATION)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        exceptions,
        vec![(
            "reservation_events".to_string(),
            "idem_key".to_string(),
            "ascii_bin".to_string()
        )]
    );
}

#[sqlx::test(migrations = "../../../migrations")]
async fn idempotency_keys_differing_only_by_case_are_distinct(pool: MySqlPool) {
    base(&pool).await;
    insert_event(&pool, [1; 16], 7, Some("Key-A"))
        .await
        .unwrap();
    insert_event(&pool, [2; 16], 7, Some("key-a"))
        .await
        .unwrap();
    let found: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM reservation_events WHERE idem_key = 'Key-A'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(found, 1);
}

#[sqlx::test(migrations = "../../../migrations")]
async fn korean_text_is_stored_and_compared_correctly(pool: MySqlPool) {
    sqlx::query("INSERT INTO complexes (id, name) VALUES (1, '한빛마을 3단지'), (2, '가람마을')")
        .execute(&pool)
        .await
        .unwrap();
    let (name, chars, bytes): (String, i64, i64) = sqlx::query_as(
        "SELECT name, CHAR_LENGTH(name), LENGTH(name) FROM complexes WHERE name = '한빛마을 3단지'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(name, "한빛마을 3단지");
    assert_eq!(chars, 8);
    assert_eq!(bytes, 20); // 한글 6자 × 3바이트 + 공백과 숫자 2바이트
    // 가나다순 정렬.
    let ordered: Vec<String> = sqlx::query_scalar("SELECT name FROM complexes ORDER BY name")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(
        ordered,
        vec!["가람마을".to_string(), "한빛마을 3단지".to_string()]
    );
}
