//! 불변 조건 검사. 검사마다 집계 SQL 하나를 쓴다. 확정(`CONFIRMED`) 상태인 예약만 센다.
//!
//! 모든 검사는 한 연결의 한 시점(일관된 스냅샷)에서 실행한다. 검사 사이에 다른 요청이 커밋돼도
//! 검사끼리 서로 다른 상태를 보고 거짓 위반을 내지 않게 하기 위함이다.

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use sqlx::{MySql, MySqlConnection, MySqlPool, QueryBuilder};

use crate::events::{ClientView, PairState, fold, read_events};
use crate::report::{ClientSummary, Report, VerifyError, Violation};

/// 응답 기록을 임시 테이블에 넣을 때 한 번에 넣는 행 수.
const CHUNK_ROWS: usize = 1000;

/// 임시 테이블의 상태 값.
const STATE_NOT_CONFIRMED: u8 = 0;
const STATE_CONFIRMED: u8 = 1;
const STATE_UNCERTAIN: u8 = 2;

/// 모든 검사를 실행한다. `events`를 주면 그 파일의 응답 기록을 DB와 양방향으로 대조한다.
pub async fn run_checks(pool: &MySqlPool, events: Option<&Path>) -> Result<Report, VerifyError> {
    // 입력이 잘못됐으면 DB를 보기 전에 실패한다.
    let view = match events {
        Some(path) => Some(fold(&read_events(path)?)),
        None => None,
    };

    // 임시 테이블은 연결 단위이므로 모든 것을 한 연결에서 처리한다.
    let mut conn = pool.acquire().await?;
    if let Some(view) = &view {
        load_client_view(&mut conn, view).await?;
    }
    // 트랜잭션 제어문은 준비된 문장으로 보낼 수 없어 그대로 보낸다.
    sqlx::raw_sql("START TRANSACTION WITH CONSISTENT SNAPSHOT")
        .execute(&mut *conn)
        .await?;
    let checked = check_all(&mut conn, view.is_some()).await;
    // 읽기만 했으므로 되돌린다. 검사가 실패했어도 연결을 풀에 깨끗하게 돌려준다.
    sqlx::raw_sql("ROLLBACK").execute(&mut *conn).await?;
    if view.is_some() {
        drop_client_tables(&mut conn).await?;
    }
    let (violations, confirmed_total, revoked_total) = checked?;

    Ok(Report {
        checked_at_ms: now_ms(),
        confirmed_total,
        revoked_total,
        client: view.as_ref().map(summarize),
        violations,
    })
}

async fn check_all(
    conn: &mut MySqlConnection,
    with_client: bool,
) -> Result<(Vec<Violation>, u64, u64), sqlx::Error> {
    let mut violations = Vec::new();
    capacity_exceeded(conn, &mut violations).await?;
    reserved_counter_mismatch(conn, &mut violations).await?;
    user_limit_exceeded(conn, &mut violations).await?;
    time_conflict(conn, &mut violations).await?;
    quota_counter_mismatch(conn, &mut violations).await?;
    cross_complex_reservation(conn, &mut violations).await?;
    broken_reference(conn, &mut violations).await?;
    user_slots_mismatch(conn, &mut violations).await?;
    event_log_mismatch(conn, &mut violations).await?;
    if with_client {
        lost_confirmation(conn, &mut violations).await?;
        unacknowledged_confirmation(conn, &mut violations).await?;
        missing_event_for_request(conn, &mut violations).await?;
    }

    let totals = sqlx::query!(
        "SELECT \
           CAST(COALESCE(SUM(status = 'CONFIRMED'), 0) AS UNSIGNED) AS `confirmed!: u64`, \
           CAST(COALESCE(SUM(status = 'REVOKED'), 0) AS UNSIGNED) AS `revoked!: u64` \
         FROM reservations"
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok((violations, totals.confirmed, totals.revoked))
}

fn summarize(view: &ClientView) -> ClientSummary {
    let mut confirmed_users: Vec<u64> = view
        .pairs
        .iter()
        .filter(|(_, state)| **state == PairState::Confirmed)
        .map(|((user_id, _), _)| *user_id)
        .collect();
    confirmed_users.sort_unstable();
    confirmed_users.dedup();
    ClientSummary {
        requests: view.requests,
        users: view.users.len() as u64,
        users_confirmed: confirmed_users.len() as u64,
        by_code: view.by_code.clone(),
        uncertain_pairs: view
            .pairs
            .values()
            .filter(|state| **state == PairState::Uncertain)
            .count() as u64,
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// 반별 확정 수가 정원을 넘는다.
async fn capacity_exceeded(
    conn: &mut MySqlConnection,
    out: &mut Vec<Violation>,
) -> Result<(), sqlx::Error> {
    let rows = sqlx::query!(
        "SELECT c.complex_id AS `complex_id!: u64`, c.id AS `class_id!: u64`, \
                c.capacity AS `capacity!: u32`, COUNT(r.id) AS `confirmed!: i64` \
         FROM classes c \
         JOIN reservations r ON r.class_id = c.id AND r.status = 'CONFIRMED' \
         GROUP BY c.id, c.complex_id, c.capacity \
         HAVING COUNT(r.id) > c.capacity \
         ORDER BY c.id"
    )
    .fetch_all(&mut *conn)
    .await?;
    for row in rows {
        out.push(Violation {
            check: "capacity_exceeded",
            complex_id: row.complex_id,
            detail: format!(
                "class {}: confirmed {} > capacity {}",
                row.class_id, row.confirmed, row.capacity
            ),
        });
    }
    Ok(())
}

/// `classes.reserved`가 실제 확정 수와 다르다.
async fn reserved_counter_mismatch(
    conn: &mut MySqlConnection,
    out: &mut Vec<Violation>,
) -> Result<(), sqlx::Error> {
    let rows = sqlx::query!(
        "SELECT c.complex_id AS `complex_id!: u64`, c.id AS `class_id!: u64`, \
                c.reserved AS `reserved!: u32`, COUNT(r.id) AS `confirmed!: i64` \
         FROM classes c \
         LEFT JOIN reservations r ON r.class_id = c.id AND r.status = 'CONFIRMED' \
         GROUP BY c.id, c.complex_id, c.reserved \
         HAVING COUNT(r.id) <> c.reserved \
         ORDER BY c.id"
    )
    .fetch_all(&mut *conn)
    .await?;
    for row in rows {
        out.push(Violation {
            check: "reserved_counter_mismatch",
            complex_id: row.complex_id,
            detail: format!(
                "class {}: reserved counter {} but confirmed {}",
                row.class_id, row.reserved, row.confirmed
            ),
        });
    }
    Ok(())
}

/// 한 사용자의 회차 내 확정 수가 1인당 상한을 넘는다.
async fn user_limit_exceeded(
    conn: &mut MySqlConnection,
    out: &mut Vec<Violation>,
) -> Result<(), sqlx::Error> {
    let rows = sqlx::query!(
        "SELECT r.complex_id AS `complex_id!: u64`, r.round_id AS `round_id!: u64`, r.user_id AS `user_id!: u64`, \
                ro.max_per_user AS `max_per_user!: u32`, COUNT(*) AS `confirmed!: i64` \
         FROM reservations r \
         JOIN rounds ro ON ro.id = r.round_id \
         WHERE r.status = 'CONFIRMED' \
         GROUP BY r.complex_id, r.round_id, r.user_id, ro.max_per_user \
         HAVING COUNT(*) > ro.max_per_user \
         ORDER BY r.round_id, r.user_id"
    )
    .fetch_all(&mut *conn)
    .await?;
    for row in rows {
        out.push(Violation {
            check: "user_limit_exceeded",
            complex_id: row.complex_id,
            detail: format!(
                "round {} user {}: confirmed {} > limit {}",
                row.round_id, row.user_id, row.confirmed, row.max_per_user
            ),
        });
    }
    Ok(())
}

/// 한 사용자의 확정 반 두 개가 같은 시간 칸을 쓴다. `user_slots`를 믿지 않고 `class_slots`로 직접 계산한다.
async fn time_conflict(
    conn: &mut MySqlConnection,
    out: &mut Vec<Violation>,
) -> Result<(), sqlx::Error> {
    let rows = sqlx::query!(
        "SELECT r1.complex_id AS `complex_id!: u64`, r1.user_id AS `user_id!: u64`, \
                r1.class_id AS `class_a!: u64`, r2.class_id AS `class_b!: u64`, COUNT(*) AS `shared_slots!: i64` \
         FROM reservations r1 \
         JOIN reservations r2 \
           ON r2.user_id = r1.user_id AND r2.round_id = r1.round_id AND r2.class_id > r1.class_id \
         JOIN class_slots s1 ON s1.class_id = r1.class_id \
         JOIN class_slots s2 ON s2.class_id = r2.class_id AND s2.slot_id = s1.slot_id \
         WHERE r1.status = 'CONFIRMED' AND r2.status = 'CONFIRMED' \
         GROUP BY r1.complex_id, r1.user_id, r1.class_id, r2.class_id \
         ORDER BY r1.user_id, r1.class_id, r2.class_id"
    )
    .fetch_all(&mut *conn)
    .await?;
    for row in rows {
        out.push(Violation {
            check: "time_conflict",
            complex_id: row.complex_id,
            detail: format!(
                "user {}: classes {} and {} share {} slot(s)",
                row.user_id, row.class_a, row.class_b, row.shared_slots
            ),
        });
    }
    Ok(())
}

/// `user_round_quota.reserved_count`가 실제 확정 수와 다르다(행이 없는 경우 포함).
async fn quota_counter_mismatch(
    conn: &mut MySqlConnection,
    out: &mut Vec<Violation>,
) -> Result<(), sqlx::Error> {
    let rows = sqlx::query!(
        "SELECT q.complex_id AS `complex_id!: u64`, q.round_id AS `round_id!: u64`, q.user_id AS `user_id!: u64`, \
                CAST(q.reserved_count AS SIGNED) AS `counter!: i64`, \
                CAST(COALESCE(a.cnt, 0) AS SIGNED) AS `confirmed!: i64` \
         FROM user_round_quota q \
         LEFT JOIN (SELECT round_id, user_id, COUNT(*) AS cnt FROM reservations \
                    WHERE status = 'CONFIRMED' GROUP BY round_id, user_id) a \
           ON a.round_id = q.round_id AND a.user_id = q.user_id \
         WHERE q.reserved_count <> COALESCE(a.cnt, 0) \
         UNION ALL \
         SELECT r.complex_id, r.round_id, r.user_id, CAST(0 AS SIGNED), CAST(COUNT(*) AS SIGNED) \
         FROM reservations r \
         LEFT JOIN user_round_quota q ON q.round_id = r.round_id AND q.user_id = r.user_id \
         WHERE r.status = 'CONFIRMED' AND q.user_id IS NULL \
         GROUP BY r.complex_id, r.round_id, r.user_id \
         ORDER BY 2, 3"
    )
    .fetch_all(&mut *conn)
    .await?;
    for row in rows {
        out.push(Violation {
            check: "quota_counter_mismatch",
            complex_id: row.complex_id,
            detail: format!(
                "round {} user {}: quota counter {} but confirmed {}",
                row.round_id, row.user_id, row.counter, row.confirmed
            ),
        });
    }
    Ok(())
}

/// 예약의 단지가 사용자나 반의 단지와 다르다.
async fn cross_complex_reservation(
    conn: &mut MySqlConnection,
    out: &mut Vec<Violation>,
) -> Result<(), sqlx::Error> {
    let rows = sqlx::query!(
        "SELECT r.complex_id AS `complex_id!: u64`, r.id AS `reservation_id!: u64`, \
                u.complex_id AS `user_complex!: u64`, c.complex_id AS `class_complex!: u64` \
         FROM reservations r \
         JOIN users u ON u.id = r.user_id \
         JOIN classes c ON c.id = r.class_id \
         WHERE r.status = 'CONFIRMED' AND (r.complex_id <> u.complex_id OR r.complex_id <> c.complex_id) \
         ORDER BY r.id"
    )
    .fetch_all(&mut *conn)
    .await?;
    for row in rows {
        out.push(Violation {
            check: "cross_complex_reservation",
            complex_id: row.complex_id,
            detail: format!(
                "reservation {}: complex {} but user complex {} and class complex {}",
                row.reservation_id, row.complex_id, row.user_complex, row.class_complex
            ),
        });
    }
    Ok(())
}

/// 예약의 참조가 깨졌다: 반이나 사용자가 없거나, 예약의 회차가 반의 회차와 다르다.
/// 외래 키를 걸지 않은 테이블이므로 여기서 확인한다. 회차가 어긋난 예약은 상한·시간 겹침 검사를
/// 피해 갈 수 있으므로 상태와 무관하게 모두 본다.
async fn broken_reference(
    conn: &mut MySqlConnection,
    out: &mut Vec<Violation>,
) -> Result<(), sqlx::Error> {
    let rows = sqlx::query!(
        "SELECT r.complex_id AS `complex_id!: u64`, r.id AS `reservation_id!: u64`, \
                r.class_id AS `class_id!: u64`, r.user_id AS `user_id!: u64`, r.round_id AS `round_id!: u64`, \
                CAST(c.id IS NULL AS SIGNED) AS `class_missing!: i64`, \
                CAST(u.id IS NULL AS SIGNED) AS `user_missing!: i64`, \
                CAST(COALESCE(c.round_id, 0) AS UNSIGNED) AS `class_round!: u64` \
         FROM reservations r \
         LEFT JOIN classes c ON c.id = r.class_id \
         LEFT JOIN users u ON u.id = r.user_id \
         WHERE c.id IS NULL OR u.id IS NULL OR r.round_id <> c.round_id \
         ORDER BY r.id"
    )
    .fetch_all(&mut *conn)
    .await?;
    for row in rows {
        let reason = if row.class_missing != 0 {
            format!("class {} does not exist", row.class_id)
        } else if row.user_missing != 0 {
            format!("user {} does not exist", row.user_id)
        } else {
            format!(
                "round {} but class {} belongs to round {}",
                row.round_id, row.class_id, row.class_round
            )
        };
        out.push(Violation {
            check: "broken_reference",
            complex_id: row.complex_id,
            detail: format!("reservation {}: {reason}", row.reservation_id),
        });
    }
    Ok(())
}

/// `user_slots`가 확정 예약의 시간 칸과 다르다. 양쪽 방향을 모두 본다:
/// 확정 예약의 칸이 `user_slots`에 없거나, 확정 예약이 없는 칸이 `user_slots`에 남아 있다.
/// 남은 칸은 그 사용자가 그 시간에 다른 반을 예약하지 못하게 막는다.
async fn user_slots_mismatch(
    conn: &mut MySqlConnection,
    out: &mut Vec<Violation>,
) -> Result<(), sqlx::Error> {
    let missing = sqlx::query!(
        "SELECT r.complex_id AS `complex_id!: u64`, r.round_id AS `round_id!: u64`, r.user_id AS `user_id!: u64`, \
                COUNT(DISTINCT cs.slot_id) AS `slots!: i64` \
         FROM reservations r \
         JOIN class_slots cs ON cs.class_id = r.class_id \
         LEFT JOIN user_slots us \
           ON us.round_id = r.round_id AND us.user_id = r.user_id AND us.slot_id = cs.slot_id \
         WHERE r.status = 'CONFIRMED' AND us.slot_id IS NULL \
         GROUP BY r.complex_id, r.round_id, r.user_id \
         ORDER BY r.round_id, r.user_id"
    )
    .fetch_all(&mut *conn)
    .await?;
    for row in missing {
        out.push(Violation {
            check: "user_slots_mismatch",
            complex_id: row.complex_id,
            detail: format!(
                "round {} user {}: {} slot(s) of confirmed classes missing from user_slots",
                row.round_id, row.user_id, row.slots
            ),
        });
    }

    let stale = sqlx::query!(
        "SELECT us.complex_id AS `complex_id!: u64`, us.round_id AS `round_id!: u64`, us.user_id AS `user_id!: u64`, \
                COUNT(*) AS `slots!: i64` \
         FROM user_slots us \
         WHERE NOT EXISTS ( \
                 SELECT 1 FROM reservations r \
                 JOIN class_slots cs ON cs.class_id = r.class_id \
                 WHERE r.status = 'CONFIRMED' AND r.round_id = us.round_id \
                   AND r.user_id = us.user_id AND cs.slot_id = us.slot_id) \
         GROUP BY us.complex_id, us.round_id, us.user_id \
         ORDER BY us.round_id, us.user_id"
    )
    .fetch_all(&mut *conn)
    .await?;
    for row in stale {
        out.push(Violation {
            check: "user_slots_mismatch",
            complex_id: row.complex_id,
            detail: format!(
                "round {} user {}: {} slot(s) left in user_slots without a confirmed class",
                row.round_id, row.user_id, row.slots
            ),
        });
    }
    Ok(())
}

/// 이벤트 기록과 예약 행이 어긋난다. 양쪽 방향을 모두 본다:
/// - 예약 행의 상태가 그 (반, 사용자)의 마지막 이벤트 종류와 다르다.
/// - 예약 행의 `last_event_id`가 마지막 이벤트를 가리키지 않는다.
/// - 이벤트 없이 예약 행만 있다.
/// - 마지막 이벤트가 확정인데 예약 행이 없다.
async fn event_log_mismatch(
    conn: &mut MySqlConnection,
    out: &mut Vec<Violation>,
) -> Result<(), sqlx::Error> {
    let rows = sqlx::query!(
        "SELECT r.complex_id AS `complex_id!: u64`, r.id AS `reservation_id!: u64`, \
                CAST(r.status AS CHAR) AS `status!: String`, \
                COALESCE(CAST(e.kind AS CHAR), '(none)') AS `last_event!: String`, \
                CAST(e.id IS NOT NULL AND e.event_id <> r.last_event_id AS SIGNED) AS `wrong_pointer!: i64` \
         FROM reservations r \
         LEFT JOIN reservation_events e \
           ON e.id = (SELECT MAX(e2.id) FROM reservation_events e2 \
                      WHERE e2.class_id = r.class_id AND e2.user_id = r.user_id) \
         WHERE e.id IS NULL OR CAST(e.kind AS CHAR) <> CAST(r.status AS CHAR) \
            OR e.event_id <> r.last_event_id \
         ORDER BY r.id"
    )
    .fetch_all(&mut *conn)
    .await?;
    for row in rows {
        let pointer = if row.wrong_pointer != 0 {
            ", last_event_id points elsewhere"
        } else {
            ""
        };
        out.push(Violation {
            check: "event_log_mismatch",
            complex_id: row.complex_id,
            detail: format!(
                "reservation {}: status {} but last event {}{pointer}",
                row.reservation_id, row.status, row.last_event
            ),
        });
    }

    let orphans = sqlx::query!(
        "SELECT e.complex_id AS `complex_id!: u64`, e.class_id AS `class_id!: u64`, e.user_id AS `user_id!: u64` \
         FROM reservation_events e \
         WHERE e.kind = 'CONFIRMED' \
           AND e.id = (SELECT MAX(e2.id) FROM reservation_events e2 \
                       WHERE e2.class_id = e.class_id AND e2.user_id = e.user_id) \
           AND NOT EXISTS (SELECT 1 FROM reservations r \
                           WHERE r.class_id = e.class_id AND r.user_id = e.user_id) \
         ORDER BY e.id"
    )
    .fetch_all(&mut *conn)
    .await?;
    for row in orphans {
        out.push(Violation {
            check: "event_log_mismatch",
            complex_id: row.complex_id,
            detail: format!(
                "class {} user {}: last event is CONFIRMED but there is no reservation row",
                row.class_id, row.user_id
            ),
        });
    }
    Ok(())
}

/// 응답 기록을 접은 결과를 임시 테이블에 넣는다. 컴파일 시점에 없는 테이블이라 매크로를 쓰지 않는다.
async fn load_client_view(
    conn: &mut MySqlConnection,
    view: &ClientView,
) -> Result<(), sqlx::Error> {
    drop_client_tables(conn).await?;
    sqlx::query(
        "CREATE TEMPORARY TABLE tmp_client_pairs (\
           user_id BIGINT UNSIGNED NOT NULL, class_id BIGINT UNSIGNED NOT NULL, \
           state TINYINT UNSIGNED NOT NULL, PRIMARY KEY (user_id, class_id))",
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "CREATE TEMPORARY TABLE tmp_client_users (user_id BIGINT UNSIGNED NOT NULL PRIMARY KEY)",
    )
    .execute(&mut *conn)
    .await?;
    // 멱등 키는 서버와 같은 정렬(대소문자 구분)로 비교한다.
    sqlx::query(
        "CREATE TEMPORARY TABLE tmp_client_keys (\
           user_id BIGINT UNSIGNED NOT NULL, class_id BIGINT UNSIGNED NOT NULL, \
           idem_key VARCHAR(64) CHARACTER SET ascii COLLATE ascii_bin NOT NULL, \
           KEY (user_id, class_id))",
    )
    .execute(&mut *conn)
    .await?;

    let pairs: Vec<(u64, u64, u8)> = view
        .pairs
        .iter()
        .map(|((user_id, class_id), state)| {
            let state = match state {
                PairState::NotConfirmed => STATE_NOT_CONFIRMED,
                PairState::Confirmed => STATE_CONFIRMED,
                PairState::Uncertain => STATE_UNCERTAIN,
            };
            (*user_id, *class_id, state)
        })
        .collect();
    for chunk in pairs.chunks(CHUNK_ROWS) {
        let mut qb =
            QueryBuilder::<MySql>::new("INSERT INTO tmp_client_pairs (user_id, class_id, state) ");
        qb.push_values(chunk, |mut b, (user_id, class_id, state)| {
            b.push_bind(*user_id).push_bind(*class_id).push_bind(*state);
        });
        qb.build().execute(&mut *conn).await?;
    }
    let users: Vec<u64> = view.users.iter().copied().collect();
    for chunk in users.chunks(CHUNK_ROWS) {
        let mut qb = QueryBuilder::<MySql>::new("INSERT INTO tmp_client_users (user_id) ");
        qb.push_values(chunk, |mut b, user_id| {
            b.push_bind(*user_id);
        });
        qb.build().execute(&mut *conn).await?;
    }
    for chunk in view.confirmed_keys.chunks(CHUNK_ROWS) {
        let mut qb = QueryBuilder::<MySql>::new(
            "INSERT INTO tmp_client_keys (user_id, class_id, idem_key) ",
        );
        qb.push_values(chunk, |mut b, (user_id, class_id, key)| {
            b.push_bind(*user_id)
                .push_bind(*class_id)
                .push_bind(key.as_str());
        });
        qb.build().execute(&mut *conn).await?;
    }
    Ok(())
}

async fn drop_client_tables(conn: &mut MySqlConnection) -> Result<(), sqlx::Error> {
    sqlx::query(
        "DROP TEMPORARY TABLE IF EXISTS tmp_client_pairs, tmp_client_users, tmp_client_keys",
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// 클라이언트가 확정으로 알고 있는 예약이 DB에 확정으로 남아 있지 않다(불변 조건 3).
/// 클라이언트가 스스로 취소한 예약은 접는 단계에서 이미 "확정 아님"이 되므로 여기에 걸리지 않는다.
async fn lost_confirmation(
    conn: &mut MySqlConnection,
    out: &mut Vec<Violation>,
) -> Result<(), sqlx::Error> {
    // 임시 테이블과 조인한 문자열 컬럼은 바이너리로 돌아올 수 있어 바이트로 받는다.
    let rows: Vec<(u64, u64, u64, Vec<u8>)> = sqlx::query_as(
        "SELECT CAST(COALESCE(c.complex_id, 0) AS UNSIGNED), t.class_id, t.user_id, \
                COALESCE(CAST(r.status AS CHAR), '(no row)') \
         FROM tmp_client_pairs t \
         LEFT JOIN classes c ON c.id = t.class_id \
         LEFT JOIN reservations r ON r.class_id = t.class_id AND r.user_id = t.user_id \
         WHERE t.state = ? AND (r.id IS NULL OR r.status <> 'CONFIRMED') \
         ORDER BY t.class_id, t.user_id",
    )
    .bind(STATE_CONFIRMED)
    .fetch_all(&mut *conn)
    .await?;
    for (complex_id, class_id, user_id, status) in rows {
        let status = String::from_utf8_lossy(&status);
        out.push(Violation {
            check: "lost_confirmation",
            complex_id,
            detail: format!(
                "class {class_id} user {user_id}: client got CONFIRMED but DB has {status}"
            ),
        });
    }
    Ok(())
}

/// DB에는 확정인데 클라이언트는 확정을 받은 적이 없다: 거절만 받았거나, 그 반을 시도한 기록이 없다.
/// 기록에 등장한 사용자만 본다(부하에 참여하지 않은 사용자의 예약은 대상이 아니다).
/// 결과를 모르는 요청이 있던 (사용자, 반)은 어느 쪽인지 알 수 없으므로 세지 않는다.
async fn unacknowledged_confirmation(
    conn: &mut MySqlConnection,
    out: &mut Vec<Violation>,
) -> Result<(), sqlx::Error> {
    let rows: Vec<(u64, u64, u64, u64)> = sqlx::query_as(
        "SELECT r.complex_id, r.class_id, r.user_id, CAST(t.user_id IS NOT NULL AS UNSIGNED) \
         FROM reservations r \
         JOIN tmp_client_users u ON u.user_id = r.user_id \
         LEFT JOIN tmp_client_pairs t ON t.user_id = r.user_id AND t.class_id = r.class_id \
         WHERE r.status = 'CONFIRMED' AND (t.user_id IS NULL OR t.state = ?) \
         ORDER BY r.class_id, r.user_id",
    )
    .bind(STATE_NOT_CONFIRMED)
    .fetch_all(&mut *conn)
    .await?;
    for (complex_id, class_id, user_id, tried) in rows {
        let reason = if tried != 0 {
            "client never got CONFIRMED"
        } else {
            "client never tried this class"
        };
        out.push(Violation {
            check: "unacknowledged_confirmation",
            complex_id,
            detail: format!("class {class_id} user {user_id}: DB has CONFIRMED but {reason}"),
        });
    }
    Ok(())
}

/// 확정을 응답받은 요청의 멱등 키가 이벤트 기록에 확정 이벤트로 남아 있지 않다.
/// 예약 행만 맞고 이력이 다른 요청의 것이면 "그 요청"이 처리됐다는 근거가 없다.
async fn missing_event_for_request(
    conn: &mut MySqlConnection,
    out: &mut Vec<Violation>,
) -> Result<(), sqlx::Error> {
    // 멱등 키 컬럼은 `ascii_bin` 정렬이라 바이너리로 돌아온다.
    let rows: Vec<(u64, u64, u64, Vec<u8>)> = sqlx::query_as(
        "SELECT CAST(COALESCE(c.complex_id, 0) AS UNSIGNED), k.class_id, k.user_id, k.idem_key \
         FROM tmp_client_keys k \
         LEFT JOIN classes c ON c.id = k.class_id \
         WHERE NOT EXISTS ( \
                 SELECT 1 FROM reservation_events e \
                 WHERE e.user_id = k.user_id AND e.class_id = k.class_id \
                   AND e.idem_key = k.idem_key AND e.kind = 'CONFIRMED') \
         ORDER BY k.class_id, k.user_id, k.idem_key",
    )
    .fetch_all(&mut *conn)
    .await?;
    for (complex_id, class_id, user_id, key) in rows {
        let key = String::from_utf8_lossy(&key);
        out.push(Violation {
            check: "missing_event_for_request",
            complex_id,
            detail: format!(
                "class {class_id} user {user_id}: no CONFIRMED event with idempotency key {key}"
            ),
        });
    }
    Ok(())
}
