//! 예약 판정 트랜잭션의 한 번의 시도 (`atomic`, 권장 구조).
//! 멱등 확인과 반·회차 확인(1~2번)은 `legacy`와 함께 쓴다.

use domain::Outcome;
use sqlx::{MySql, Transaction};
use uuid::Uuid;

use super::db_error::{DbFailure, classify};
use super::{
    Judge, JudgeError, OP_RESERVE, ReserveInput, ReserveResult, RetryReason, Stop, before_commit,
};

pub(super) const CK_QUOTA_WITHIN_MAX: &str = "ck_quota_within_max";
pub(super) const UQ_EVENTS_IDEM: &str = "uq_events_idem";
pub(super) const PRIMARY: &str = "PRIMARY";

pub(super) type Tx = Transaction<'static, MySql>;

/// 거절: 트랜잭션을 되돌려 아무것도 남기지 않는다.
pub(super) async fn reject(tx: Tx, outcome: Outcome) -> Result<ReserveResult, Stop> {
    tx.rollback().await.map_err(before_commit)?;
    Ok(ReserveResult::Rejected(outcome))
}

/// 판정에 들어간 뒤의 거절. 다만 같은 멱등 키의 요청이 먼저 확정됐다면 그 확정을 돌려준다.
///
/// 같은 키의 요청 둘이 동시에 들어오면, 뒤의 요청은 1번의 멱등 확인을 통과한 뒤(앞의 요청이 아직
/// 커밋 전이라 보이지 않는다) 반의 행 잠금에서 기다린다. 앞의 요청이 커밋하고 나면 뒤의 요청에게는
/// "좌석 없음"이나 "이미 예약함" 등으로 보인다. 그대로 거절하면 성공한 요청과 같은 키인데 실패를
/// 응답하게 되므로, 되돌린 뒤 새 시점에서 멱등 키를 다시 확인한다.
pub(super) async fn reject_unless_replayed(
    judge: &Judge,
    tx: Tx,
    input: &ReserveInput,
    outcome: Outcome,
) -> Result<ReserveResult, Stop> {
    tx.rollback().await.map_err(before_commit)?;
    let confirmed = sqlx::query_scalar!(
        "SELECT r.id AS `id!: u64` \
         FROM reservation_events e \
         JOIN reservations r ON r.class_id = e.class_id AND r.user_id = e.user_id \
         WHERE e.complex_id = ? AND e.user_id = ? AND e.idem_key = ? AND e.class_id = ? \
           AND e.kind = 'CONFIRMED' AND r.last_event_id = e.event_id",
        input.complex_id,
        input.user_id,
        input.idem_key,
        input.class_id
    )
    .fetch_optional(&judge.pool)
    .await
    .map_err(before_commit)?;
    Ok(match confirmed {
        Some(reservation_id) => ReserveResult::Confirmed {
            reservation_id,
            replayed: true,
        },
        None => ReserveResult::Rejected(outcome),
    })
}

pub(super) async fn fail<T>(tx: Tx, err: JudgeError) -> Result<T, Stop> {
    tx.rollback().await.map_err(before_commit)?;
    Err(Stop::Fail(err))
}

/// 1~2번(멱등 확인, 반·회차 확인)을 통과한 반.
pub(super) struct OpenClass {
    pub round_id: u64,
    pub max_per_user: u32,
    pub capacity: u32,
}

/// 1~2번의 결과: 판정을 계속하거나, 여기서 끝난 결과.
pub(super) enum Gate {
    Proceed(Tx, OpenClass),
    Done(ReserveResult),
}

/// 1. 멱등 확인과 2. 반·회차 확인. 두 판정 방식이 함께 쓴다.
pub(super) async fn check_request(
    judge: &Judge,
    mut tx: Tx,
    input: &ReserveInput,
) -> Result<Gate, Stop> {
    // 1. 멱등 확인: 같은 키로 이미 기록된 확정이 있으면 그것을 돌려준다.
    //    단, 그 확정이 예약의 현재 상태일 때만이다. 그 뒤에 취소됐다면 옛 키로 "확정"을 돌려주지 않는다.
    let prior = sqlx::query!(
        "SELECT e.class_id AS `class_id!: u64`, CAST(e.kind AS CHAR) AS `kind!: String`, \
                r.id AS `reservation_id?: u64`, \
                CAST(COALESCE(r.last_event_id = e.event_id, 0) AS SIGNED) AS `is_current!: i64` \
         FROM reservation_events e \
         LEFT JOIN reservations r ON r.class_id = e.class_id AND r.user_id = e.user_id \
         WHERE e.complex_id = ? AND e.user_id = ? AND e.idem_key = ?",
        input.complex_id,
        input.user_id,
        input.idem_key
    )
    .fetch_optional(&mut *tx)
    .await
    .map_err(before_commit)?;
    if let Some(prior) = prior {
        let same_request =
            prior.class_id == input.class_id && prior.kind == Outcome::Confirmed.as_str();
        return match prior.reservation_id {
            Some(reservation_id) if same_request && prior.is_current != 0 => {
                tx.rollback().await.map_err(before_commit)?;
                Ok(Gate::Done(ReserveResult::Confirmed {
                    reservation_id,
                    replayed: true,
                }))
            }
            // 이벤트는 있는데 예약 행이 없다. 정합성이 깨진 상태이므로 성공으로 답하지 않는다.
            None if same_request => fail(tx, JudgeError::Unknown).await,
            _ => fail(tx, JudgeError::IdempotencyKeyReused).await,
        };
    }

    // 2. 반과 회차를 확인한다. 오픈 여부는 DB의 시계로 판정한다.
    let class = sqlx::query!(
        "SELECT c.complex_id AS `complex_id!: u64`, c.round_id AS `round_id!: u64`, \
                ro.max_per_user AS `max_per_user!: u32`, c.capacity AS `capacity!: u32`, \
                CAST(NOW(6) < ro.open_at AS SIGNED) AS `not_open!: i64`, \
                CAST(NOW(6) >= ro.close_at AS SIGNED) AS `closed!: i64` \
         FROM classes c JOIN rounds ro ON ro.id = c.round_id WHERE c.id = ?",
        input.class_id
    )
    .fetch_optional(&mut *tx)
    .await
    .map_err(before_commit)?;
    let Some(class) = class else {
        return fail(tx, JudgeError::NotFound).await;
    };
    if class.complex_id != input.complex_id {
        return fail(tx, JudgeError::Forbidden).await;
    }
    if class.round_id != input.round_id {
        return fail(tx, JudgeError::NotFound).await;
    }
    if class.not_open != 0 {
        // 오픈 전에는 이 회차에 확정된 예약이 있을 수 없으므로 멱등 키를 다시 확인하지 않는다.
        return reject(tx, Outcome::NotOpen).await.map(Gate::Done);
    }
    if class.closed != 0 {
        return reject_unless_replayed(judge, tx, input, Outcome::Closed)
            .await
            .map(Gate::Done);
    }
    Ok(Gate::Proceed(
        tx,
        OpenClass {
            round_id: class.round_id,
            max_per_user: class.max_per_user,
            capacity: class.capacity,
        },
    ))
}

pub(super) async fn attempt(judge: &Judge, input: &ReserveInput) -> Result<ReserveResult, Stop> {
    let tx = judge.begin().await?;
    let _timer = judge.tx_timer(OP_RESERVE);
    let (mut tx, class) = match check_request(judge, tx, input).await? {
        Gate::Proceed(tx, class) => (tx, class),
        Gate::Done(result) => return Ok(result),
    };

    // 3. 좌석: 조건부 갱신의 영향 행 수로 판정한다. 이 행 잠금이 같은 반의 요청을 줄 세운다.
    let seat = sqlx::query!(
        "UPDATE classes SET reserved = reserved + 1 WHERE id = ? AND reserved < capacity",
        input.class_id
    )
    .execute(&mut *tx)
    .await
    .map_err(before_commit)?;
    if seat.rows_affected() == 0 {
        return reject_unless_replayed(judge, tx, input, Outcome::SoldOut).await;
    }

    // 잠금을 기다리는 동안 회차가 마감됐을 수 있다. 잠금을 잡은 지금 시각으로 다시 확인한다.
    // (마감 시각 자체는 이 트랜잭션이 시작할 때의 값이다. 판정 도중에 관리자가 바꾼 시각은 다음 요청부터 적용된다.)
    let closed_now = sqlx::query_scalar!(
        "SELECT CAST(NOW(6) >= close_at AS SIGNED) AS `closed!: i64` FROM rounds WHERE id = ?",
        class.round_id
    )
    .fetch_one(&mut *tx)
    .await
    .map_err(before_commit)?;
    if closed_now != 0 {
        return reject_unless_replayed(judge, tx, input, Outcome::Closed).await;
    }

    // 4. 예약 행: (반, 사용자)당 한 행. 먼저 넣어 보고, 이미 있으면 그 행을 읽는다.
    //    없는 행을 잠금 읽기로 먼저 찾으면 색인의 빈 구간이 잠겨, 다른 반의 요청과 서로 교착한다.
    let event_id = Uuid::now_v7();
    let inserted = sqlx::query!(
        "INSERT INTO reservations (complex_id, round_id, class_id, user_id, status, last_event_id) \
         VALUES (?, ?, ?, ?, 'CONFIRMED', ?)",
        input.complex_id,
        input.round_id,
        input.class_id,
        input.user_id,
        event_id.as_bytes().as_slice()
    )
    .execute(&mut *tx)
    .await;
    let reservation_id = match inserted {
        Ok(done) => done.last_insert_id(),
        Err(err) if matches!(classify(&err), DbFailure::Duplicate { .. }) => {
            let existing = sqlx::query!(
                "SELECT id AS `id!: u64`, CAST(status AS CHAR) AS `status!: String` \
                 FROM reservations WHERE class_id = ? AND user_id = ? FOR UPDATE",
                input.class_id,
                input.user_id
            )
            .fetch_one(&mut *tx)
            .await
            .map_err(before_commit)?;
            if existing.status == Outcome::Confirmed.as_str() {
                return reject_unless_replayed(judge, tx, input, Outcome::Duplicate).await;
            }
            // 취소된 행을 다시 확정으로 바꾼다.
            sqlx::query!(
                "UPDATE reservations SET status = 'CONFIRMED', last_event_id = ? WHERE id = ?",
                event_id.as_bytes().as_slice(),
                existing.id
            )
            .execute(&mut *tx)
            .await
            .map_err(before_commit)?;
            existing.id
        }
        Err(err) => return Err(before_commit(err)),
    };

    // 5. 1인당 상한: DB의 CHECK 제약이 판정한다.
    let quota = sqlx::query!(
        "INSERT INTO user_round_quota (round_id, user_id, complex_id, reserved_count, max_count) \
         VALUES (?, ?, ?, 1, ?) ON DUPLICATE KEY UPDATE reserved_count = reserved_count + 1",
        input.round_id,
        input.user_id,
        input.complex_id,
        class.max_per_user
    )
    .execute(&mut *tx)
    .await;
    if let Err(err) = quota {
        return match classify(&err) {
            DbFailure::CheckViolated { name } if name == CK_QUOTA_WITHIN_MAX => {
                reject_unless_replayed(judge, tx, input, Outcome::LimitExceeded).await
            }
            _ => Err(before_commit(err)),
        };
    }

    // 6. 시간 겹침: 사용자의 시간 칸에 대한 유일 제약이 판정한다.
    let slots = sqlx::query!(
        "INSERT INTO user_slots (round_id, user_id, slot_id, complex_id, class_id) \
         SELECT ?, ?, slot_id, ?, class_id FROM class_slots WHERE class_id = ?",
        input.round_id,
        input.user_id,
        input.complex_id,
        input.class_id
    )
    .execute(&mut *tx)
    .await;
    if let Err(err) = slots {
        return match classify(&err) {
            DbFailure::Duplicate { index } if index == PRIMARY => {
                reject_unless_replayed(judge, tx, input, Outcome::TimeConflict).await
            }
            _ => Err(before_commit(err)),
        };
    }

    // 7. 이벤트 기록.
    let event = sqlx::query!(
        "INSERT INTO reservation_events (complex_id, round_id, class_id, user_id, event_id, kind, idem_key) \
         VALUES (?, ?, ?, ?, ?, 'CONFIRMED', ?)",
        input.complex_id,
        input.round_id,
        input.class_id,
        input.user_id,
        event_id.as_bytes().as_slice(),
        input.idem_key
    )
    .execute(&mut *tx)
    .await;
    if let Err(err) = event {
        return match classify(&err) {
            // 같은 멱등 키의 요청이 동시에 들어와 먼저 기록됐다. 되돌리고 처음부터 다시 하면 1번에서 그 결과를 돌려준다.
            DbFailure::Duplicate { index } if index == UQ_EVENTS_IDEM => {
                tx.rollback().await.map_err(before_commit)?;
                Err(Stop::Retry(RetryReason::Idem))
            }
            _ => Err(before_commit(err)),
        };
    }

    // 외부 호출 흉내(`UPSTREAM_IN_TX`가 켜진 경우). 연결과 잠금을 쥔 채 기다린다.
    // 권장 구조에서는 끄는 실험용 예외다.
    judge.upstream_before_commit().await;

    // 8. 커밋. 여기서 실패하면 반영 여부를 알 수 없다.
    tx.commit()
        .await
        .map_err(|_| Stop::Fail(JudgeError::Unknown))?;
    Ok(ReserveResult::Confirmed {
        reservation_id,
        replayed: false,
    })
}
