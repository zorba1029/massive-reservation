//! 취소 판정 트랜잭션의 한 번의 시도.

use domain::Outcome;
use sqlx::{MySql, Transaction};
use uuid::Uuid;

use super::db_error::{DbFailure, classify};
use super::{
    CancelInput, CancelResult, Judge, JudgeError, OP_CANCEL, RetryReason, Stop, before_commit,
};

const UQ_EVENTS_IDEM: &str = "uq_events_idem";

type Tx = Transaction<'static, MySql>;

async fn finish(tx: Tx, result: CancelResult) -> Result<CancelResult, Stop> {
    tx.rollback().await.map_err(before_commit)?;
    Ok(result)
}

async fn fail<T>(tx: Tx, err: JudgeError) -> Result<T, Stop> {
    tx.rollback().await.map_err(before_commit)?;
    Err(Stop::Fail(err))
}

pub(super) async fn attempt(judge: &Judge, input: &CancelInput) -> Result<CancelResult, Stop> {
    let mut tx = judge.begin().await?;
    let _timer = judge.tx_timer(OP_CANCEL);

    // 예약 행을 잠금 없이 읽어 대상 반을 안다. 잠금은 아래에서 정해진 순서(반 → 예약)로 잡는다.
    let reservation = sqlx::query!(
        "SELECT complex_id AS `complex_id!: u64`, round_id AS `round_id!: u64`, class_id AS `class_id!: u64`, \
                user_id AS `user_id!: u64`, CAST(status AS CHAR) AS `status!: String` \
         FROM reservations WHERE id = ?",
        input.reservation_id
    )
    .fetch_optional(&mut *tx)
    .await
    .map_err(before_commit)?;
    let Some(reservation) = reservation else {
        return fail(tx, JudgeError::NotFound).await;
    };
    if reservation.user_id != input.user_id || reservation.complex_id != input.complex_id {
        return fail(tx, JudgeError::Forbidden).await;
    }

    // 멱등 확인: 같은 키로 이미 기록된 취소가 있으면 그 결과를 돌려준다.
    // 단, 그 취소가 예약의 현재 상태일 때만이다. 그 뒤에 다시 예약했다면 옛 키로 "취소됨"을 돌려주지 않는다.
    let prior = sqlx::query!(
        "SELECT e.class_id AS `class_id!: u64`, CAST(e.kind AS CHAR) AS `kind!: String`, \
                CAST(r.last_event_id = e.event_id AS SIGNED) AS `is_current!: i64` \
         FROM reservation_events e \
         JOIN reservations r ON r.id = ? \
         WHERE e.complex_id = ? AND e.user_id = ? AND e.idem_key = ?",
        input.reservation_id,
        input.complex_id,
        input.user_id,
        input.idem_key
    )
    .fetch_optional(&mut *tx)
    .await
    .map_err(before_commit)?;
    if let Some(prior) = prior {
        let same_request =
            prior.class_id == reservation.class_id && prior.kind == Outcome::Cancelled.as_str();
        if same_request && prior.is_current != 0 {
            return finish(tx, CancelResult::Cancelled { replayed: true }).await;
        }
        return fail(tx, JudgeError::IdempotencyKeyReused).await;
    }

    // 이미 취소된 예약의 재요청.
    if reservation.status != Outcome::Confirmed.as_str() {
        return finish(tx, CancelResult::Cancelled { replayed: true }).await;
    }

    // 좌석 반환. 이 행 잠금이 같은 반의 예약·취소를 줄 세운다.
    let seat = sqlx::query!(
        "UPDATE classes SET reserved = reserved - 1 WHERE id = ? AND reserved > 0",
        reservation.class_id
    )
    .execute(&mut *tx)
    .await
    .map_err(before_commit)?;

    // 마감 뒤에는 취소할 수 없다. 잠금을 기다리는 동안 마감됐을 수 있으므로 잠금을 잡은 뒤의 시각으로 판정한다.
    let closed = sqlx::query_scalar!(
        "SELECT CAST(NOW(6) >= close_at AS SIGNED) AS `closed!: i64` FROM rounds WHERE id = ?",
        reservation.round_id
    )
    .fetch_optional(&mut *tx)
    .await
    .map_err(before_commit)?;
    match closed {
        None => return fail(tx, JudgeError::NotFound).await,
        Some(flag) if flag != 0 => {
            return finish(tx, CancelResult::Rejected(Outcome::Closed)).await;
        }
        Some(_) => {}
    }

    // 잠금을 잡은 뒤 상태를 다시 확인한다. 그 사이에 다른 요청이 먼저 취소했을 수 있다.
    let status = sqlx::query_scalar!(
        "SELECT CAST(status AS CHAR) AS `status!: String` FROM reservations WHERE id = ? FOR UPDATE",
        input.reservation_id
    )
    .fetch_one(&mut *tx)
    .await
    .map_err(before_commit)?;
    if status != Outcome::Confirmed.as_str() {
        // 위의 좌석 반환도 함께 되돌려진다.
        return finish(tx, CancelResult::Cancelled { replayed: true }).await;
    }
    // 확정 상태인데 반환할 좌석이 없다면 카운터가 이미 어긋나 있다. 더 어긋나게 만들지 않고 멈춘다.
    if seat.rows_affected() == 0 {
        return fail(tx, JudgeError::Db(sqlx::Error::RowNotFound)).await;
    }

    let event_id = Uuid::now_v7();
    sqlx::query!(
        "UPDATE reservations SET status = 'CANCELLED', last_event_id = ? WHERE id = ?",
        event_id.as_bytes().as_slice(),
        input.reservation_id
    )
    .execute(&mut *tx)
    .await
    .map_err(before_commit)?;

    let quota = sqlx::query!(
        "UPDATE user_round_quota SET reserved_count = reserved_count - 1 \
         WHERE round_id = ? AND user_id = ? AND reserved_count > 0",
        reservation.round_id,
        input.user_id
    )
    .execute(&mut *tx)
    .await
    .map_err(before_commit)?;
    if quota.rows_affected() == 0 {
        return fail(tx, JudgeError::Db(sqlx::Error::RowNotFound)).await;
    }

    sqlx::query!(
        "DELETE FROM user_slots WHERE round_id = ? AND user_id = ? AND class_id = ?",
        reservation.round_id,
        input.user_id,
        reservation.class_id
    )
    .execute(&mut *tx)
    .await
    .map_err(before_commit)?;

    let event = sqlx::query!(
        "INSERT INTO reservation_events (complex_id, round_id, class_id, user_id, event_id, kind, idem_key) \
         VALUES (?, ?, ?, ?, ?, 'CANCELLED', ?)",
        input.complex_id,
        reservation.round_id,
        reservation.class_id,
        input.user_id,
        event_id.as_bytes().as_slice(),
        input.idem_key
    )
    .execute(&mut *tx)
    .await;
    if let Err(err) = event {
        return match classify(&err) {
            // 같은 키의 취소가 동시에 들어와 먼저 기록됐다. 다시 하면 위의 멱등 확인에서 그 결과를 돌려준다.
            DbFailure::Duplicate { index } if index == UQ_EVENTS_IDEM => {
                tx.rollback().await.map_err(before_commit)?;
                Err(Stop::Retry(RetryReason::Idem))
            }
            _ => Err(before_commit(err)),
        };
    }

    // 커밋. 여기서 실패하면 반영 여부를 알 수 없다.
    tx.commit()
        .await
        .map_err(|_| Stop::Fail(JudgeError::Unknown))?;
    Ok(CancelResult::Cancelled { replayed: false })
}
