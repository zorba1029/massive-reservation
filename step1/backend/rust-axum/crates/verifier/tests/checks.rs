//! 정합성 검증 도구가 위반을 실제로 잡아내는지 확인한다.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::Write;
use std::path::PathBuf;

use sqlx::MySqlPool;
use verifier::{Report, VerifyError, run_checks};

/// 테스트 데이터의 ID 모음.
/// 단지 1: 사용자 U1~U3, 반 A~E (모두 정원 2). 단지 2: 반 X.
/// 반 A와 B는 시간 칸 1을 함께 쓴다(겹침). C, D, E는 서로 겹치지 않는다.
struct Ids;

impl Ids {
    const U1: u64 = 1;
    const U2: u64 = 2;
    const U3: u64 = 3;
    const A: u64 = 1;
    const B: u64 = 2;
    const C: u64 = 3;
    const D: u64 = 4;
    const E: u64 = 5;
    const X: u64 = 11;
}

async fn exec(pool: &MySqlPool, sql: &str) {
    sqlx::query(sql)
        .execute(pool)
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"));
}

async fn fixture(pool: &MySqlPool) {
    exec(
        pool,
        "INSERT INTO complexes (id, name) VALUES (1, 'c1'), (2, 'c2')",
    )
    .await;
    exec(
        pool,
        "INSERT INTO users (id, complex_id, login, password_hash, dong, ho, name) VALUES \
         (1, 1, 'c1_u1', 'x', '101', '101', 'u1'), (2, 1, 'c1_u2', 'x', '101', '102', 'u2'), \
         (3, 1, 'c1_u3', 'x', '101', '103', 'u3'), (11, 2, 'c2_u1', 'x', '101', '101', 'v1')",
    )
    .await;
    exec(
        pool,
        "INSERT INTO courses (id, complex_id, name) VALUES (1, 1, 'yoga'), (2, 2, 'swim')",
    )
    .await;
    exec(
        pool,
        "INSERT INTO instructors (id, complex_id, name) VALUES (1, 1, 'kim'), (2, 2, 'lee')",
    )
    .await;
    exec(
        pool,
        "INSERT INTO rounds (id, complex_id, target_month, open_at, close_at, max_per_user) VALUES \
         (1, 1, '2026-12', '2026-11-24 00:00:00', '2026-11-30 00:00:00', 3), \
         (2, 2, '2026-12', '2026-11-24 00:00:00', '2026-11-30 00:00:00', 3)",
    )
    .await;
    exec(
        pool,
        "INSERT INTO classes (id, complex_id, round_id, course_id, instructor_id, days_mask, start_block, block_count, capacity) VALUES \
         (1, 1, 1, 1, 1, 1, 0, 2, 2), (2, 1, 1, 1, 1, 1, 1, 2, 2), (3, 1, 1, 1, 1, 1, 10, 1, 2), \
         (4, 1, 1, 1, 1, 1, 20, 1, 2), (5, 1, 1, 1, 1, 1, 30, 1, 2), (11, 2, 2, 2, 2, 1, 0, 1, 2)",
    )
    .await;
    exec(
        pool,
        "INSERT INTO class_slots (class_id, slot_id, complex_id) VALUES \
         (1, 0, 1), (1, 1, 1), (2, 1, 1), (2, 2, 1), (3, 10, 1), (4, 20, 1), (5, 30, 1), (11, 0, 2)",
    )
    .await;
}

/// 예약 행과 이벤트만 넣는다(카운터는 건드리지 않는다).
async fn raw_reservation(
    pool: &MySqlPool,
    complex_id: u64,
    class_id: u64,
    user_id: u64,
    status: &str,
) {
    let round_id = if class_id == Ids::X { 2 } else { 1 };
    sqlx::query(
        "INSERT INTO reservations (complex_id, round_id, class_id, user_id, status, last_event_id) \
         VALUES (?, ?, ?, ?, ?, UUID_TO_BIN(UUID()))",
    )
    .bind(complex_id)
    .bind(round_id)
    .bind(class_id)
    .bind(user_id)
    .bind(status)
    .execute(pool)
    .await
    .unwrap();
    raw_event(pool, complex_id, class_id, user_id, "CONFIRMED").await;
    if status != "CONFIRMED" {
        raw_event(pool, complex_id, class_id, user_id, status).await;
    }
    point_at_last_event(pool, class_id, user_id).await;
}

/// 예약 행의 `last_event_id`를 그 (반, 사용자)의 마지막 이벤트로 맞춘다.
async fn point_at_last_event(pool: &MySqlPool, class_id: u64, user_id: u64) {
    sqlx::query(
        "UPDATE reservations r SET r.last_event_id = \
           (SELECT e.event_id FROM reservation_events e \
            WHERE e.class_id = r.class_id AND e.user_id = r.user_id ORDER BY e.id DESC LIMIT 1) \
         WHERE r.class_id = ? AND r.user_id = ?",
    )
    .bind(class_id)
    .bind(user_id)
    .execute(pool)
    .await
    .unwrap();
}

async fn raw_event(pool: &MySqlPool, complex_id: u64, class_id: u64, user_id: u64, kind: &str) {
    let round_id = if class_id == Ids::X { 2 } else { 1 };
    sqlx::query(
        "INSERT INTO reservation_events (complex_id, round_id, class_id, user_id, event_id, kind) \
         VALUES (?, ?, ?, ?, UUID_TO_BIN(UUID()), ?)",
    )
    .bind(complex_id)
    .bind(round_id)
    .bind(class_id)
    .bind(user_id)
    .bind(kind)
    .execute(pool)
    .await
    .unwrap();
}

/// 일관된 확정 예약: 예약 행, 이벤트, 반의 확정 수, 사용자 예약 수, 사용자 시간 칸을 함께 갱신한다.
async fn confirm(pool: &MySqlPool, class_id: u64, user_id: u64) {
    let (complex_id, round_id) = if class_id == Ids::X {
        (2u64, 2u64)
    } else {
        (1, 1)
    };
    raw_reservation(pool, complex_id, class_id, user_id, "CONFIRMED").await;
    sqlx::query("UPDATE classes SET reserved = reserved + 1 WHERE id = ?")
        .bind(class_id)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO user_round_quota (round_id, user_id, complex_id, reserved_count, max_count) VALUES (?, ?, ?, 1, 3) \
         ON DUPLICATE KEY UPDATE reserved_count = reserved_count + 1",
    )
    .bind(round_id)
    .bind(user_id)
    .bind(complex_id)
    .execute(pool)
    .await
    .unwrap();
    // 겹치는 반을 일부러 확정하는 테스트가 있으므로 이미 있는 칸은 건너뛴다.
    sqlx::query(
        "INSERT IGNORE INTO user_slots (round_id, user_id, slot_id, complex_id, class_id) \
         SELECT ?, ?, slot_id, ?, class_id FROM class_slots WHERE class_id = ?",
    )
    .bind(round_id)
    .bind(user_id)
    .bind(complex_id)
    .bind(class_id)
    .execute(pool)
    .await
    .unwrap();
}

fn checks(report: &Report) -> Vec<&str> {
    report.violations.iter().map(|v| v.check).collect()
}

fn count_of(report: &Report, check: &str) -> usize {
    report
        .violations
        .iter()
        .filter(|v| v.check == check)
        .count()
}

fn success_file(lines: &[&str]) -> tempfile::NamedTempFile {
    let mut file = tempfile::NamedTempFile::new().unwrap();
    for line in lines {
        writeln!(file, "{line}").unwrap();
    }
    file.flush().unwrap();
    file
}

#[sqlx::test(migrations = "../../../migrations")]
async fn clean_db_has_no_violations(pool: MySqlPool) {
    fixture(&pool).await;
    confirm(&pool, Ids::A, Ids::U1).await;
    confirm(&pool, Ids::A, Ids::U2).await;
    let report = run_checks(&pool, None).await.unwrap();
    assert!(report.violations.is_empty(), "{:?}", report.violations);
    assert_eq!(report.confirmed_total, 2);
    assert_eq!(report.revoked_total, 0);
    assert_eq!(report.client_successes, None);
}

#[sqlx::test(migrations = "../../../migrations")]
async fn detects_capacity_exceeded(pool: MySqlPool) {
    fixture(&pool).await;
    confirm(&pool, Ids::A, Ids::U1).await;
    confirm(&pool, Ids::A, Ids::U2).await;
    // 정원 2인 반에 세 번째 확정을 카운터 갱신 없이 밀어 넣는다.
    raw_reservation(&pool, 1, Ids::A, Ids::U3, "CONFIRMED").await;
    let report = run_checks(&pool, None).await.unwrap();
    assert_eq!(
        count_of(&report, "capacity_exceeded"),
        1,
        "{:?}",
        report.violations
    );
    assert_eq!(
        count_of(&report, "reserved_counter_mismatch"),
        1,
        "{:?}",
        report.violations
    );
    let violation = report
        .violations
        .iter()
        .find(|v| v.check == "capacity_exceeded")
        .unwrap();
    assert_eq!(violation.complex_id, 1);
}

#[sqlx::test(migrations = "../../../migrations")]
async fn cancelled_rows_are_not_counted(pool: MySqlPool) {
    fixture(&pool).await;
    confirm(&pool, Ids::A, Ids::U1).await;
    confirm(&pool, Ids::A, Ids::U2).await;
    raw_reservation(&pool, 1, Ids::A, Ids::U3, "CANCELLED").await;
    let report = run_checks(&pool, None).await.unwrap();
    assert!(report.violations.is_empty(), "{:?}", report.violations);
    assert_eq!(report.confirmed_total, 2);
}

#[sqlx::test(migrations = "../../../migrations")]
async fn detects_user_limit_exceeded(pool: MySqlPool) {
    fixture(&pool).await;
    confirm(&pool, Ids::A, Ids::U1).await;
    confirm(&pool, Ids::C, Ids::U1).await;
    confirm(&pool, Ids::D, Ids::U1).await;
    // 상한 3을 넘는 네 번째 확정. 상한 CHECK를 피하려고 카운터 갱신 없이 넣는다.
    raw_reservation(&pool, 1, Ids::E, Ids::U1, "CONFIRMED").await;
    let report = run_checks(&pool, None).await.unwrap();
    assert_eq!(
        count_of(&report, "user_limit_exceeded"),
        1,
        "{:?}",
        report.violations
    );
}

#[sqlx::test(migrations = "../../../migrations")]
async fn detects_time_conflict(pool: MySqlPool) {
    fixture(&pool).await;
    confirm(&pool, Ids::A, Ids::U1).await;
    confirm(&pool, Ids::B, Ids::U1).await;
    let report = run_checks(&pool, None).await.unwrap();
    assert_eq!(
        checks(&report),
        vec!["time_conflict"],
        "{:?}",
        report.violations
    );
}

#[sqlx::test(migrations = "../../../migrations")]
async fn detects_cross_complex(pool: MySqlPool) {
    fixture(&pool).await;
    // 단지 1의 사용자가 단지 2의 반을 예약했다.
    raw_reservation(&pool, 1, Ids::X, Ids::U1, "CONFIRMED").await;
    let report = run_checks(&pool, None).await.unwrap();
    assert_eq!(
        count_of(&report, "cross_complex_reservation"),
        1,
        "{:?}",
        report.violations
    );
}

#[sqlx::test(migrations = "../../../migrations")]
async fn detects_lost_confirmation(pool: MySqlPool) {
    fixture(&pool).await;
    confirm(&pool, Ids::A, Ids::U1).await;
    confirm(&pool, Ids::A, Ids::U2).await;
    let file = success_file(&[
        r#"{"class_id": 1, "user_id": 1}"#,
        r#"{"class_id": 1, "user_id": 2}"#,
        r#"{"class_id": 3, "user_id": 3}"#,
    ]);
    let report = run_checks(&pool, Some(file.path())).await.unwrap();
    assert_eq!(
        checks(&report),
        vec!["lost_confirmation"],
        "{:?}",
        report.violations
    );
    assert_eq!(report.client_successes, Some(3));
}

#[sqlx::test(migrations = "../../../migrations")]
async fn cancelled_reservation_counts_as_lost_confirmation(pool: MySqlPool) {
    fixture(&pool).await;
    raw_reservation(&pool, 1, Ids::A, Ids::U1, "CANCELLED").await;
    let file = success_file(&[r#"{"class_id": 1, "user_id": 1}"#]);
    let report = run_checks(&pool, Some(file.path())).await.unwrap();
    assert_eq!(
        count_of(&report, "lost_confirmation"),
        1,
        "{:?}",
        report.violations
    );
}

#[sqlx::test(migrations = "../../../migrations")]
async fn detects_event_log_mismatch(pool: MySqlPool) {
    fixture(&pool).await;
    confirm(&pool, Ids::A, Ids::U1).await;
    // 마지막 이벤트는 취소인데 예약 행은 확정으로 남아 있다.
    raw_event(&pool, 1, Ids::A, Ids::U1, "CANCELLED").await;
    let report = run_checks(&pool, None).await.unwrap();
    assert_eq!(
        checks(&report),
        vec!["event_log_mismatch"],
        "{:?}",
        report.violations
    );
}

#[sqlx::test(migrations = "../../../migrations")]
async fn detects_confirmed_event_without_reservation_row(pool: MySqlPool) {
    fixture(&pool).await;
    // 이벤트는 기록됐는데 예약 행이 없다.
    raw_event(&pool, 1, Ids::A, Ids::U1, "CONFIRMED").await;
    let report = run_checks(&pool, None).await.unwrap();
    assert_eq!(
        checks(&report),
        vec!["event_log_mismatch"],
        "{:?}",
        report.violations
    );
}

#[sqlx::test(migrations = "../../../migrations")]
async fn detects_last_event_id_pointing_elsewhere(pool: MySqlPool) {
    fixture(&pool).await;
    confirm(&pool, Ids::A, Ids::U1).await;
    exec(&pool, "UPDATE reservations SET last_event_id = UUID_TO_BIN(UUID()) WHERE class_id = 1 AND user_id = 1").await;
    let report = run_checks(&pool, None).await.unwrap();
    assert_eq!(
        checks(&report),
        vec!["event_log_mismatch"],
        "{:?}",
        report.violations
    );
}

#[sqlx::test(migrations = "../../../migrations")]
async fn detects_reservation_in_wrong_round(pool: MySqlPool) {
    fixture(&pool).await;
    confirm(&pool, Ids::A, Ids::U1).await;
    // 반 A는 회차 1인데 예약 행은 회차 2로 기록됐다(상한·시간 겹침 검사를 피해 가는 경로).
    exec(
        &pool,
        "UPDATE reservations SET round_id = 2 WHERE class_id = 1 AND user_id = 1",
    )
    .await;
    let report = run_checks(&pool, None).await.unwrap();
    assert_eq!(
        count_of(&report, "broken_reference"),
        1,
        "{:?}",
        report.violations
    );
}

#[sqlx::test(migrations = "../../../migrations")]
async fn detects_reservation_for_missing_class_or_user(pool: MySqlPool) {
    fixture(&pool).await;
    exec(
        &pool,
        "INSERT INTO reservations (complex_id, round_id, class_id, user_id, status, last_event_id) VALUES \
         (1, 1, 999, 1, 'CONFIRMED', UUID_TO_BIN(UUID())), (1, 1, 1, 888, 'CONFIRMED', UUID_TO_BIN(UUID()))",
    )
    .await;
    let report = run_checks(&pool, None).await.unwrap();
    assert_eq!(
        count_of(&report, "broken_reference"),
        2,
        "{:?}",
        report.violations
    );
}

#[sqlx::test(migrations = "../../../migrations")]
async fn detects_user_slot_left_behind_after_cancel(pool: MySqlPool) {
    fixture(&pool).await;
    raw_reservation(&pool, 1, Ids::C, Ids::U1, "CANCELLED").await;
    // 취소됐는데 시간 칸이 남아 있다. 이 사용자는 그 시간에 다른 반을 예약하지 못하게 된다.
    exec(&pool, "INSERT INTO user_slots (round_id, user_id, slot_id, complex_id, class_id) VALUES (1, 1, 10, 1, 3)").await;
    let report = run_checks(&pool, None).await.unwrap();
    assert_eq!(
        checks(&report),
        vec!["user_slots_mismatch"],
        "{:?}",
        report.violations
    );
}

#[sqlx::test(migrations = "../../../migrations")]
async fn detects_confirmed_reservation_without_user_slots(pool: MySqlPool) {
    fixture(&pool).await;
    confirm(&pool, Ids::C, Ids::U1).await;
    exec(&pool, "DELETE FROM user_slots WHERE user_id = 1").await;
    let report = run_checks(&pool, None).await.unwrap();
    assert_eq!(
        checks(&report),
        vec!["user_slots_mismatch"],
        "{:?}",
        report.violations
    );
}

#[sqlx::test(migrations = "../../../migrations")]
async fn counts_revoked(pool: MySqlPool) {
    fixture(&pool).await;
    raw_reservation(&pool, 1, Ids::A, Ids::U1, "REVOKED").await;
    let report = run_checks(&pool, None).await.unwrap();
    assert_eq!(report.revoked_total, 1);
    assert!(report.violations.is_empty(), "{:?}", report.violations);
}

#[sqlx::test(migrations = "../../../migrations")]
async fn missing_success_file_is_an_input_error(pool: MySqlPool) {
    fixture(&pool).await;
    let path = PathBuf::from("/nonexistent/successes.jsonl");
    let err = run_checks(&pool, Some(&path)).await.unwrap_err();
    assert!(matches!(err, VerifyError::SuccessFileMissing(p) if p == path));
}

#[sqlx::test(migrations = "../../../migrations")]
async fn empty_success_file_is_an_input_error(pool: MySqlPool) {
    fixture(&pool).await;
    let file = success_file(&[]);
    let err = run_checks(&pool, Some(file.path())).await.unwrap_err();
    assert!(matches!(err, VerifyError::SuccessFileEmpty(_)), "{err:?}");
}

#[sqlx::test(migrations = "../../../migrations")]
async fn malformed_success_line_is_an_input_error(pool: MySqlPool) {
    fixture(&pool).await;
    let file = success_file(&[r#"{"class_id": 1, "user_id": 1}"#, "not json"]);
    let err = run_checks(&pool, Some(file.path())).await.unwrap_err();
    assert!(
        matches!(err, VerifyError::SuccessFileMalformed { line: 2 }),
        "{err:?}"
    );
}
