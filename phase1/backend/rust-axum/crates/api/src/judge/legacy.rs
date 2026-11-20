//! 세고 나서 넣는 판정 (`JUDGE=legacy`). 비교 대상으로 일부러 넣은 경로다 **[가정]**.
//!
//! 흔히 보는 "읽고 → 판단하고 → 쓰는" 모양을 한 트랜잭션 안에서 재현한다. 확정 수를 잠금 읽기
//! (`FOR UPDATE`)로 세어 정원·중복·상한을 애플리케이션에서 판단한 뒤 기록한다. 잠금 읽기가 그 반의
//! 확정 행 전체와 사이 구간(빈 구간 포함)을 잠그므로, 같은 반의 요청이 줄 서고 서로 다른 요청끼리
//! 교착이 흔하다. 그 비용을 재는 것이 목적이므로 고치지 않는다.
//!
//! `atomic`의 잠금 순서 규칙은 따르지 않는다. 두 방식을 한 서버에서 섞어 쓰지 않으므로 서로 교착할
//! 일은 없다. 불변 조건은 지킨다: 판단이 틀리더라도 DB의 최종 방어선(정원 CHECK, (반, 사용자) 유일,
//! 상한 CHECK, 시간 칸 유일, 멱등 키 유일)이 막는다.

use domain::Outcome;
use uuid::Uuid;

use super::db_error::{DbFailure, classify};
use super::reserve::{
    CK_QUOTA_WITHIN_MAX, Gate, PRIMARY, Tx, UQ_EVENTS_IDEM, check_request, reject_unless_replayed,
};
use super::{Judge, OP_RESERVE, ReserveInput, ReserveResult, RetryReason, Stop, before_commit};

const UQ_RESERVATIONS_CLASS_USER: &str = "uq_reservations_class_user";
const CK_CLASSES_RESERVED_WITHIN_CAPACITY: &str = "ck_classes_reserved_within_capacity";

/// 기록 단계(7번)에서 DB의 최종 방어선에 걸린 경우의 거절. 그 밖의 오류는 커밋 전 오류로 다룬다.
async fn rejected_by_constraint(
    judge: &Judge,
    tx: Tx,
    input: &ReserveInput,
    err: sqlx::Error,
) -> Result<ReserveResult, Stop> {
    let outcome = match classify(&err) {
        DbFailure::CheckViolated { name } if name == CK_CLASSES_RESERVED_WITHIN_CAPACITY => {
            Outcome::SoldOut
        }
        DbFailure::CheckViolated { name } if name == CK_QUOTA_WITHIN_MAX => Outcome::LimitExceeded,
        DbFailure::Duplicate { index } if index == UQ_RESERVATIONS_CLASS_USER => Outcome::Duplicate,
        // user_slots의 기본 키 (라운드, 사용자, 시간 칸)
        DbFailure::Duplicate { index } if index == PRIMARY => Outcome::TimeConflict,
        // 같은 멱등 키의 요청이 동시에 들어와 먼저 기록됐다. 되돌리고 처음부터 다시 하면 1번에서 그 결과를 돌려준다.
        DbFailure::Duplicate { index } if index == UQ_EVENTS_IDEM => {
            tx.rollback().await.map_err(before_commit)?;
            return Err(Stop::Retry(RetryReason::Idem));
        }
        _ => return Err(before_commit(err)),
    };
    reject_unless_replayed(judge, tx, input, outcome).await
}

pub(super) async fn attempt(judge: &Judge, input: &ReserveInput) -> Result<ReserveResult, Stop> {
    let tx = judge.begin().await?;
    let _timer = judge.tx_timer(OP_RESERVE);
    // 1. 멱등 확인, 2. 반과 회차 확인: atomic과 같다.
    let (mut tx, class) = match check_request(judge, tx, input).await? {
        Gate::Proceed(tx, class) => (tx, class),
        Gate::Done(result) => return Ok(result),
    };

    // 3. 정원: 그 반의 확정 수를 잠금 읽기로 센다. 그 반의 확정 행 전체와 사이 구간이 잠긴다.
    let confirmed = sqlx::query_scalar!(
        "SELECT COUNT(*) AS `n!: i64` FROM reservations \
         WHERE class_id = ? AND status = 'CONFIRMED' FOR UPDATE",
        input.class_id
    )
    .fetch_one(&mut *tx)
    .await
    .map_err(before_commit)?;
    if confirmed >= i64::from(class.capacity) {
        return reject_unless_replayed(judge, tx, input, Outcome::SoldOut).await;
    }

    // 4. 중복: 내 예약 행을 잠금 읽기로 찾는다. 없으면 색인의 빈 구간이 잠긴다.
    let mine = sqlx::query!(
        "SELECT id AS `id!: u64`, CAST(status AS CHAR) AS `status!: String` \
         FROM reservations WHERE class_id = ? AND user_id = ? FOR UPDATE",
        input.class_id,
        input.user_id
    )
    .fetch_optional(&mut *tx)
    .await
    .map_err(before_commit)?;
    if mine
        .as_ref()
        .is_some_and(|row| row.status == Outcome::Confirmed.as_str())
    {
        return reject_unless_replayed(judge, tx, input, Outcome::Duplicate).await;
    }

    // 5. 1인당 상한: 이 회차의 내 확정 수를 잠금 읽기로 센다.
    let my_count = sqlx::query_scalar!(
        "SELECT COUNT(*) AS `n!: i64` FROM reservations \
         WHERE round_id = ? AND user_id = ? AND status = 'CONFIRMED' FOR UPDATE",
        class.round_id,
        input.user_id
    )
    .fetch_one(&mut *tx)
    .await
    .map_err(before_commit)?;
    if my_count >= i64::from(class.max_per_user) {
        return reject_unless_replayed(judge, tx, input, Outcome::LimitExceeded).await;
    }

    // 6. 시간 겹침: 내 확정 반들의 시간 칸과 이 반의 시간 칸이 겹치는지 본다.
    //    (동시에 들어온 내 다른 요청은 7번의 시간 칸 유일 제약이 막는다.)
    let overlaps = sqlx::query_scalar!(
        "SELECT COUNT(*) AS `n!: i64` \
         FROM reservations r \
         JOIN class_slots mine ON mine.class_id = r.class_id \
         JOIN class_slots target ON target.slot_id = mine.slot_id AND target.class_id = ? \
         WHERE r.round_id = ? AND r.user_id = ? AND r.status = 'CONFIRMED'",
        input.class_id,
        class.round_id,
        input.user_id
    )
    .fetch_one(&mut *tx)
    .await
    .map_err(before_commit)?;
    if overlaps > 0 {
        return reject_unless_replayed(judge, tx, input, Outcome::TimeConflict).await;
    }

    // 7. 기록. 판단이 틀렸다면 DB의 최종 방어선이 막는다.
    let event_id = Uuid::now_v7();
    let reservation_id = match &mine {
        // 취소된 행을 다시 확정으로 바꾼다.
        Some(row) => {
            if let Err(err) = sqlx::query!(
                "UPDATE reservations SET status = 'CONFIRMED', last_event_id = ? WHERE id = ?",
                event_id.as_bytes().as_slice(),
                row.id
            )
            .execute(&mut *tx)
            .await
            {
                return rejected_by_constraint(judge, tx, input, err).await;
            }
            row.id
        }
        None => match sqlx::query!(
            "INSERT INTO reservations (complex_id, round_id, class_id, user_id, status, last_event_id) \
             VALUES (?, ?, ?, ?, 'CONFIRMED', ?)",
            input.complex_id,
            class.round_id,
            input.class_id,
            input.user_id,
            event_id.as_bytes().as_slice()
        )
        .execute(&mut *tx)
        .await
        {
            Ok(done) => done.last_insert_id(),
            Err(err) => return rejected_by_constraint(judge, tx, input, err).await,
        },
    };

    // 좌석 수: 세어 본 결과를 믿고 조건 없이 올린다. 정원 CHECK가 최종 방어선이다.
    if let Err(err) = sqlx::query!(
        "UPDATE classes SET reserved = reserved + 1 WHERE id = ?",
        input.class_id
    )
    .execute(&mut *tx)
    .await
    {
        return rejected_by_constraint(judge, tx, input, err).await;
    }

    // 반의 행 잠금을 기다리는 동안 회차가 마감됐을 수 있다. 지금 시각으로 다시 확인한다.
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

    if let Err(err) = sqlx::query!(
        "INSERT INTO user_round_quota (round_id, user_id, complex_id, reserved_count, max_count) \
         VALUES (?, ?, ?, 1, ?) ON DUPLICATE KEY UPDATE reserved_count = reserved_count + 1",
        class.round_id,
        input.user_id,
        input.complex_id,
        class.max_per_user
    )
    .execute(&mut *tx)
    .await
    {
        return rejected_by_constraint(judge, tx, input, err).await;
    }

    if let Err(err) = sqlx::query!(
        "INSERT INTO user_slots (round_id, user_id, slot_id, complex_id, class_id) \
         SELECT ?, ?, slot_id, ?, class_id FROM class_slots WHERE class_id = ?",
        class.round_id,
        input.user_id,
        input.complex_id,
        input.class_id
    )
    .execute(&mut *tx)
    .await
    {
        return rejected_by_constraint(judge, tx, input, err).await;
    }

    if let Err(err) = sqlx::query!(
        "INSERT INTO reservation_events (complex_id, round_id, class_id, user_id, event_id, kind, idem_key) \
         VALUES (?, ?, ?, ?, ?, 'CONFIRMED', ?)",
        input.complex_id,
        class.round_id,
        input.class_id,
        input.user_id,
        event_id.as_bytes().as_slice(),
        input.idem_key
    )
    .execute(&mut *tx)
    .await
    {
        return rejected_by_constraint(judge, tx, input, err).await;
    }

    // 외부 호출 흉내(`UPSTREAM_IN_TX`가 켜진 경우). 연결과 잠금을 쥔 채 기다린다.
    judge.upstream_before_commit().await;

    // 8. 커밋. 여기서 실패하면 반영 여부를 알 수 없다.
    tx.commit()
        .await
        .map_err(|_| Stop::Fail(super::JudgeError::Unknown))?;
    Ok(ReserveResult::Confirmed {
        reservation_id,
        replayed: false,
    })
}
