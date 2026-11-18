//! 불변 조건 검사. 검사마다 집계 SQL 하나를 쓴다. 확정(`CONFIRMED`) 상태인 예약만 센다.

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use sqlx::{MySql, MySqlPool, QueryBuilder};

use crate::report::{Report, VerifyError, Violation};

/// 성공 응답을 임시 테이블에 넣을 때 한 번에 넣는 행 수.
const CHUNK_ROWS: usize = 1000;

/// 부하 발생기가 `CONFIRMED` 응답마다 남기는 한 줄.
#[derive(Debug, Deserialize)]
struct SuccessLine {
    class_id: u64,
    user_id: u64,
}

/// 모든 검사를 실행한다. `successes`를 주면 그 파일의 성공 응답이 DB에 확정으로 남아 있는지도 확인한다.
pub async fn run_checks(pool: &MySqlPool, successes: Option<&Path>) -> Result<Report, VerifyError> {
    // 입력이 잘못됐으면 DB를 보기 전에 실패한다.
    let success_lines = match successes {
        Some(path) => Some(read_successes(path).await?),
        None => None,
    };

    let mut violations = Vec::new();
    capacity_exceeded(pool, &mut violations).await?;
    reserved_counter_mismatch(pool, &mut violations).await?;
    user_limit_exceeded(pool, &mut violations).await?;
    time_conflict(pool, &mut violations).await?;
    quota_counter_mismatch(pool, &mut violations).await?;
    cross_complex_reservation(pool, &mut violations).await?;
    broken_reference(pool, &mut violations).await?;
    user_slots_mismatch(pool, &mut violations).await?;
    event_log_mismatch(pool, &mut violations).await?;
    if let Some(lines) = &success_lines {
        lost_confirmation(pool, lines, &mut violations).await?;
    }

    let totals = sqlx::query!(
        "SELECT \
           CAST(COALESCE(SUM(status = 'CONFIRMED'), 0) AS UNSIGNED) AS `confirmed!: u64`, \
           CAST(COALESCE(SUM(status = 'REVOKED'), 0) AS UNSIGNED) AS `revoked!: u64` \
         FROM reservations"
    )
    .fetch_one(pool)
    .await?;

    Ok(Report {
        checked_at_ms: now_ms(),
        confirmed_total: totals.confirmed,
        revoked_total: totals.revoked,
        client_successes: success_lines.map(|lines| lines.len() as u64),
        violations,
    })
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

async fn read_successes(path: &Path) -> Result<Vec<SuccessLine>, VerifyError> {
    let text = tokio::fs::read_to_string(path)
        .await
        .map_err(|_| VerifyError::SuccessFileMissing(path.to_path_buf()))?;
    let mut lines = Vec::new();
    for (index, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let parsed: SuccessLine = serde_json::from_str(line)
            .map_err(|_| VerifyError::SuccessFileMalformed { line: index + 1 })?;
        lines.push(parsed);
    }
    if lines.is_empty() {
        return Err(VerifyError::SuccessFileEmpty(path.to_path_buf()));
    }
    Ok(lines)
}

/// 반별 확정 수가 정원을 넘는다.
async fn capacity_exceeded(pool: &MySqlPool, out: &mut Vec<Violation>) -> Result<(), sqlx::Error> {
    let rows = sqlx::query!(
        "SELECT c.complex_id AS `complex_id!: u64`, c.id AS `class_id!: u64`, \
                c.capacity AS `capacity!: u32`, COUNT(r.id) AS `confirmed!: i64` \
         FROM classes c \
         JOIN reservations r ON r.class_id = c.id AND r.status = 'CONFIRMED' \
         GROUP BY c.id, c.complex_id, c.capacity \
         HAVING COUNT(r.id) > c.capacity \
         ORDER BY c.id"
    )
    .fetch_all(pool)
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
    pool: &MySqlPool,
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
    .fetch_all(pool)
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
    pool: &MySqlPool,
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
    .fetch_all(pool)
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
async fn time_conflict(pool: &MySqlPool, out: &mut Vec<Violation>) -> Result<(), sqlx::Error> {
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
    .fetch_all(pool)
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
    pool: &MySqlPool,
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
    .fetch_all(pool)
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
    pool: &MySqlPool,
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
    .fetch_all(pool)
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
async fn broken_reference(pool: &MySqlPool, out: &mut Vec<Violation>) -> Result<(), sqlx::Error> {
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
    .fetch_all(pool)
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
    pool: &MySqlPool,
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
    .fetch_all(pool)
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
    .fetch_all(pool)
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
async fn event_log_mismatch(pool: &MySqlPool, out: &mut Vec<Violation>) -> Result<(), sqlx::Error> {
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
    .fetch_all(pool)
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
    .fetch_all(pool)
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

/// 부하 발생기가 성공 응답을 받은 예약이 DB에 확정으로 남아 있지 않다.
/// 성공 응답 파일의 계약: 부하 발생기는 자기가 취소한 예약을 파일에서 뺀다. 그래서 파일에 있는데
/// DB에서 취소·번복 상태인 예약은 "성공을 응답한 예약이 사라진 것"으로 본다.
async fn lost_confirmation(
    pool: &MySqlPool,
    lines: &[SuccessLine],
    out: &mut Vec<Violation>,
) -> Result<(), sqlx::Error> {
    // 임시 테이블은 연결 단위이므로 한 연결에서 처리한다. 컴파일 시점에 없는 테이블이라 매크로를 쓰지 않는다.
    let mut conn = pool.acquire().await?;
    sqlx::query("DROP TEMPORARY TABLE IF EXISTS tmp_client_successes")
        .execute(&mut *conn)
        .await?;
    sqlx::query(
        "CREATE TEMPORARY TABLE tmp_client_successes (\
           class_id BIGINT UNSIGNED NOT NULL, user_id BIGINT UNSIGNED NOT NULL, KEY (class_id, user_id))",
    )
    .execute(&mut *conn)
    .await?;
    for chunk in lines.chunks(CHUNK_ROWS) {
        let mut qb =
            QueryBuilder::<MySql>::new("INSERT INTO tmp_client_successes (class_id, user_id) ");
        qb.push_values(chunk, |mut b, line| {
            b.push_bind(line.class_id).push_bind(line.user_id);
        });
        qb.build().execute(&mut *conn).await?;
    }
    let rows: Vec<(u64, u64, u64, String)> = sqlx::query_as(
        "SELECT CAST(COALESCE(c.complex_id, 0) AS UNSIGNED), t.class_id, t.user_id, \
                COALESCE(CAST(r.status AS CHAR), '(no row)') \
         FROM tmp_client_successes t \
         LEFT JOIN classes c ON c.id = t.class_id \
         LEFT JOIN reservations r ON r.class_id = t.class_id AND r.user_id = t.user_id \
         WHERE r.id IS NULL OR r.status <> 'CONFIRMED' \
         ORDER BY t.class_id, t.user_id",
    )
    .fetch_all(&mut *conn)
    .await?;
    sqlx::query("DROP TEMPORARY TABLE IF EXISTS tmp_client_successes")
        .execute(&mut *conn)
        .await?;
    for (complex_id, class_id, user_id, status) in rows {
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
