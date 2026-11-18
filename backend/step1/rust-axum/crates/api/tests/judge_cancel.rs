//! 취소 판정 트랜잭션.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use api::judge::{CancelInput, CancelResult, Judge, JudgeError, ReserveInput, ReserveResult};
use common::{ids, scalar_i64, seed_small, violations};
use domain::Outcome;
use sqlx::MySqlPool;

fn judge(pool: &MySqlPool) -> Judge {
    Judge::new(pool.clone(), 2)
}

async fn reserve(
    pool: &MySqlPool,
    user_id: u64,
    class_id: u64,
    key: &str,
) -> Result<ReserveResult, JudgeError> {
    let input = ReserveInput {
        complex_id: ids::COMPLEX_1,
        user_id,
        round_id: ids::ROUND_1,
        class_id,
        idem_key: key.to_string(),
    };
    judge(pool).reserve(&input).await
}

async fn confirm(pool: &MySqlPool, user_id: u64, class_id: u64, key: &str) -> u64 {
    match reserve(pool, user_id, class_id, key).await {
        Ok(ReserveResult::Confirmed { reservation_id, .. }) => reservation_id,
        other => panic!("확정이어야 한다: {other:?}"),
    }
}

async fn cancel(
    pool: &MySqlPool,
    user_id: u64,
    reservation_id: u64,
    key: &str,
) -> Result<CancelResult, JudgeError> {
    let input = CancelInput {
        complex_id: ids::COMPLEX_1,
        user_id,
        reservation_id,
        idem_key: key.to_string(),
    };
    judge(pool).cancel(&input).await
}

async fn reserved(pool: &MySqlPool, class_id: u64) -> i64 {
    scalar_i64(
        pool,
        &format!("SELECT reserved FROM classes WHERE id = {class_id}"),
    )
    .await
}

#[sqlx::test(migrations = "../../../../common/rust/migrations")]
async fn cancel_returns_the_seat_and_clears_everything(pool: MySqlPool) {
    seed_small(&pool).await;
    let id = confirm(&pool, ids::user(2), ids::A, "r1").await;
    let result = cancel(&pool, ids::user(2), id, "c1").await;
    assert!(
        matches!(result, Ok(CancelResult::Cancelled { replayed: false })),
        "{result:?}"
    );

    assert_eq!(reserved(&pool, ids::A).await, 0);
    assert_eq!(
        scalar_i64(
            &pool,
            &format!("SELECT COUNT(*) FROM reservations WHERE id = {id} AND status = 'CANCELLED'")
        )
        .await,
        1
    );
    assert_eq!(
        scalar_i64(
            &pool,
            "SELECT reserved_count FROM user_round_quota WHERE user_id = 2"
        )
        .await,
        0
    );
    assert_eq!(
        scalar_i64(&pool, "SELECT COUNT(*) FROM user_slots WHERE user_id = 2").await,
        0
    );
    assert_eq!(
        scalar_i64(
            &pool,
            "SELECT COUNT(*) FROM reservation_events WHERE user_id = 2"
        )
        .await,
        2
    );
    assert_eq!(
        scalar_i64(&pool, "SELECT COUNT(*) FROM reservations r JOIN reservation_events e ON e.event_id = r.last_event_id WHERE r.user_id = 2 AND e.kind = 'CANCELLED' AND e.idem_key = 'c1'").await,
        1
    );
    assert_eq!(violations(&pool).await, Vec::<String>::new());
}

#[sqlx::test(migrations = "../../../../common/rust/migrations")]
async fn cancelling_twice_is_idempotent(pool: MySqlPool) {
    seed_small(&pool).await;
    // 다른 사용자의 확정이 하나 있어야 좌석이 두 번 반환됐는지 드러난다.
    confirm(&pool, ids::user(3), ids::A, "other").await;
    let id = confirm(&pool, ids::user(2), ids::A, "r1").await;
    cancel(&pool, ids::user(2), id, "c1").await.unwrap();
    // 같은 키로 다시, 그리고 다른 키로 다시.
    for key in ["c1", "c2"] {
        let again = cancel(&pool, ids::user(2), id, key).await;
        assert!(
            matches!(again, Ok(CancelResult::Cancelled { replayed: true })),
            "{key}: {again:?}"
        );
    }
    assert_eq!(reserved(&pool, ids::A).await, 1);
    assert_eq!(
        scalar_i64(
            &pool,
            "SELECT COUNT(*) FROM reservation_events WHERE user_id = 2 AND kind = 'CANCELLED'"
        )
        .await,
        1
    );
    assert_eq!(violations(&pool).await, Vec::<String>::new());
}

#[sqlx::test(migrations = "../../../../common/rust/migrations")]
async fn can_reserve_again_after_cancel(pool: MySqlPool) {
    seed_small(&pool).await;
    let id = confirm(&pool, ids::user(2), ids::A, "r1").await;
    cancel(&pool, ids::user(2), id, "c1").await.unwrap();
    let again = confirm(&pool, ids::user(2), ids::A, "r2").await;
    assert_eq!(again, id, "같은 예약 행을 다시 쓴다");
    assert_eq!(
        scalar_i64(&pool, "SELECT COUNT(*) FROM reservations WHERE user_id = 2").await,
        1
    );
    assert_eq!(reserved(&pool, ids::A).await, 1);
    assert_eq!(
        scalar_i64(
            &pool,
            "SELECT reserved_count FROM user_round_quota WHERE user_id = 2"
        )
        .await,
        1
    );
    assert_eq!(violations(&pool).await, Vec::<String>::new());
}

#[sqlx::test(migrations = "../../../../common/rust/migrations")]
async fn seat_freed_by_cancel_goes_to_another_user(pool: MySqlPool) {
    seed_small(&pool).await;
    let id = confirm(&pool, ids::user(2), ids::F, "r1").await;
    let full = reserve(&pool, ids::user(3), ids::F, "r2").await;
    assert!(
        matches!(full, Ok(ReserveResult::Rejected(Outcome::SoldOut))),
        "{full:?}"
    );
    cancel(&pool, ids::user(2), id, "c1").await.unwrap();
    confirm(&pool, ids::user(3), ids::F, "r3").await;
    assert_eq!(reserved(&pool, ids::F).await, 1);
    assert_eq!(violations(&pool).await, Vec::<String>::new());
}

#[sqlx::test(migrations = "../../../../common/rust/migrations")]
async fn cancel_frees_the_time_slots(pool: MySqlPool) {
    seed_small(&pool).await;
    let id = confirm(&pool, ids::user(2), ids::A, "r1").await;
    cancel(&pool, ids::user(2), id, "c1").await.unwrap();
    // A와 시간이 겹치는 B를 이제 예약할 수 있다.
    confirm(&pool, ids::user(2), ids::B, "r2").await;
    assert_eq!(violations(&pool).await, Vec::<String>::new());
}

#[sqlx::test(migrations = "../../../../common/rust/migrations")]
async fn cancel_keeps_slots_of_other_classes(pool: MySqlPool) {
    seed_small(&pool).await;
    let a = confirm(&pool, ids::user(2), ids::A, "r1").await;
    confirm(&pool, ids::user(2), ids::C, "r2").await;
    cancel(&pool, ids::user(2), a, "c1").await.unwrap();
    assert_eq!(
        scalar_i64(
            &pool,
            "SELECT COUNT(*) FROM user_slots WHERE user_id = 2 AND class_id = 3"
        )
        .await,
        6
    );
    assert_eq!(
        scalar_i64(
            &pool,
            "SELECT reserved_count FROM user_round_quota WHERE user_id = 2"
        )
        .await,
        1
    );
    assert_eq!(violations(&pool).await, Vec::<String>::new());
}

#[sqlx::test(migrations = "../../../../common/rust/migrations")]
async fn cannot_cancel_someone_elses_reservation(pool: MySqlPool) {
    seed_small(&pool).await;
    let id = confirm(&pool, ids::user(2), ids::A, "r1").await;
    let result = cancel(&pool, ids::user(3), id, "c1").await;
    assert!(matches!(result, Err(JudgeError::Forbidden)), "{result:?}");
    assert_eq!(reserved(&pool, ids::A).await, 1);
    assert_eq!(
        scalar_i64(
            &pool,
            &format!("SELECT COUNT(*) FROM reservations WHERE id = {id} AND status = 'CONFIRMED'")
        )
        .await,
        1
    );
}

#[sqlx::test(migrations = "../../../../common/rust/migrations")]
async fn cancel_after_close_is_rejected(pool: MySqlPool) {
    seed_small(&pool).await;
    let id = confirm(&pool, ids::user(2), ids::A, "r1").await;
    sqlx::query("UPDATE rounds SET open_at = NOW(6) - INTERVAL 2 DAY, close_at = NOW(6) - INTERVAL 1 SECOND WHERE id = 1")
        .execute(&pool)
        .await
        .unwrap();
    let result = cancel(&pool, ids::user(2), id, "c1").await;
    assert!(
        matches!(result, Ok(CancelResult::Rejected(Outcome::Closed))),
        "{result:?}"
    );
    assert_eq!(reserved(&pool, ids::A).await, 1);
}

#[sqlx::test(migrations = "../../../../common/rust/migrations")]
async fn unknown_reservation_is_not_found(pool: MySqlPool) {
    seed_small(&pool).await;
    let result = cancel(&pool, ids::user(2), 9999, "c1").await;
    assert!(matches!(result, Err(JudgeError::NotFound)), "{result:?}");
}

#[sqlx::test(migrations = "../../../../common/rust/migrations")]
async fn reserve_key_cannot_be_reused_for_cancel(pool: MySqlPool) {
    seed_small(&pool).await;
    let id = confirm(&pool, ids::user(2), ids::A, "r1").await;
    let result = cancel(&pool, ids::user(2), id, "r1").await;
    assert!(
        matches!(result, Err(JudgeError::IdempotencyKeyReused)),
        "{result:?}"
    );
    assert_eq!(reserved(&pool, ids::A).await, 1);
}

#[sqlx::test(migrations = "../../../../common/rust/migrations")]
async fn cancel_key_is_not_replayed_after_reserving_again(pool: MySqlPool) {
    seed_small(&pool).await;
    let id = confirm(&pool, ids::user(2), ids::A, "r1").await;
    cancel(&pool, ids::user(2), id, "c1").await.unwrap();
    confirm(&pool, ids::user(2), ids::A, "r2").await;
    // 다시 예약한 뒤 옛 취소 키를 쓰면 "취소됨"을 돌려주지 않는다. 실제로는 확정 상태이기 때문이다.
    let result = cancel(&pool, ids::user(2), id, "c1").await;
    assert!(
        matches!(result, Err(JudgeError::IdempotencyKeyReused)),
        "{result:?}"
    );
    assert_eq!(reserved(&pool, ids::A).await, 1);
    assert_eq!(violations(&pool).await, Vec::<String>::new());
}
