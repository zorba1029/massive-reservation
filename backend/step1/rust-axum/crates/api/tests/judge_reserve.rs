//! 예약 판정 트랜잭션: 응답 종류별 결과와, 거절 뒤에 아무것도 남지 않는지.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use api::judge::db_error::{DbFailure, classify};
use api::judge::{Judge, JudgeError, ReserveInput, ReserveResult};
use common::{ids, scalar_i64, seed_small, violations};
use domain::Outcome;
use sqlx::MySqlPool;

fn judge(pool: &MySqlPool) -> Judge {
    Judge::new(pool.clone(), 2)
}

fn input(user_id: u64, class_id: u64, key: &str) -> ReserveInput {
    let (complex_id, round_id) = if class_id == ids::X {
        (ids::COMPLEX_2, ids::ROUND_2)
    } else {
        (ids::COMPLEX_1, ids::ROUND_1)
    };
    ReserveInput {
        complex_id,
        user_id,
        round_id,
        class_id,
        idem_key: key.to_string(),
    }
}

async fn reserve(
    pool: &MySqlPool,
    user_id: u64,
    class_id: u64,
    key: &str,
) -> Result<ReserveResult, JudgeError> {
    judge(pool).reserve(&input(user_id, class_id, key)).await
}

async fn reserved(pool: &MySqlPool, class_id: u64) -> i64 {
    scalar_i64(
        pool,
        &format!("SELECT reserved FROM classes WHERE id = {class_id}"),
    )
    .await
}

fn confirmed_id(result: Result<ReserveResult, JudgeError>) -> u64 {
    match result {
        Ok(ReserveResult::Confirmed { reservation_id, .. }) => reservation_id,
        other => panic!("확정이어야 한다: {other:?}"),
    }
}

fn assert_rejected(result: Result<ReserveResult, JudgeError>, expected: Outcome) {
    match result {
        Ok(ReserveResult::Rejected(outcome)) => assert_eq!(outcome, expected),
        other => panic!("{expected:?} 거절이어야 한다: {other:?}"),
    }
}

#[sqlx::test(migrations = "../../../../common/rust/migrations")]
async fn confirms_and_records_everything(pool: MySqlPool) {
    seed_small(&pool).await;
    let result = reserve(&pool, ids::user(2), ids::A, "k1").await;
    assert!(
        matches!(
            result,
            Ok(ReserveResult::Confirmed {
                replayed: false,
                ..
            })
        ),
        "{result:?}"
    );
    let reservation_id = confirmed_id(result);

    assert_eq!(reserved(&pool, ids::A).await, 1);
    assert_eq!(
        scalar_i64(&pool, &format!("SELECT COUNT(*) FROM reservations WHERE id = {reservation_id} AND status = 'CONFIRMED' AND user_id = 2 AND class_id = 1 AND round_id = 1 AND complex_id = 1")).await,
        1
    );
    assert_eq!(
        scalar_i64(
            &pool,
            "SELECT reserved_count FROM user_round_quota WHERE round_id = 1 AND user_id = 2"
        )
        .await,
        1
    );
    assert_eq!(
        scalar_i64(
            &pool,
            "SELECT max_count FROM user_round_quota WHERE round_id = 1 AND user_id = 2"
        )
        .await,
        3
    );
    let class_slots =
        scalar_i64(&pool, "SELECT COUNT(*) FROM class_slots WHERE class_id = 1").await;
    assert_eq!(class_slots, 6);
    assert_eq!(
        scalar_i64(
            &pool,
            "SELECT COUNT(*) FROM user_slots WHERE user_id = 2 AND class_id = 1"
        )
        .await,
        class_slots
    );
    assert_eq!(
        scalar_i64(&pool, "SELECT COUNT(*) FROM reservation_events WHERE user_id = 2 AND class_id = 1 AND kind = 'CONFIRMED' AND idem_key = 'k1'").await,
        1
    );
    assert_eq!(
        scalar_i64(&pool, "SELECT COUNT(*) FROM reservations r JOIN reservation_events e ON e.event_id = r.last_event_id WHERE r.user_id = 2").await,
        1
    );
    assert_eq!(violations(&pool).await, Vec::<String>::new());
}

#[sqlx::test(migrations = "../../../../common/rust/migrations")]
async fn sold_out_when_full(pool: MySqlPool) {
    seed_small(&pool).await;
    confirmed_id(reserve(&pool, ids::user(2), ids::F, "k1").await);
    assert_rejected(
        reserve(&pool, ids::user(3), ids::F, "k2").await,
        Outcome::SoldOut,
    );
    assert_eq!(reserved(&pool, ids::F).await, 1);
    assert_eq!(
        scalar_i64(&pool, "SELECT COUNT(*) FROM reservations WHERE user_id = 3").await,
        0
    );
    assert_eq!(violations(&pool).await, Vec::<String>::new());
}

#[sqlx::test(migrations = "../../../../common/rust/migrations")]
async fn duplicate_when_already_confirmed(pool: MySqlPool) {
    seed_small(&pool).await;
    confirmed_id(reserve(&pool, ids::user(2), ids::A, "k1").await);
    assert_rejected(
        reserve(&pool, ids::user(2), ids::A, "k2").await,
        Outcome::Duplicate,
    );
    assert_eq!(reserved(&pool, ids::A).await, 1);
    assert_eq!(violations(&pool).await, Vec::<String>::new());
}

#[sqlx::test(migrations = "../../../../common/rust/migrations")]
async fn limit_exceeded_on_fourth_class(pool: MySqlPool) {
    seed_small(&pool).await;
    for (class, key) in [(ids::C, "k1"), (ids::D, "k2"), (ids::E, "k3")] {
        confirmed_id(reserve(&pool, ids::user(2), class, key).await);
    }
    assert_rejected(
        reserve(&pool, ids::user(2), ids::A, "k4").await,
        Outcome::LimitExceeded,
    );
    assert_eq!(reserved(&pool, ids::A).await, 0);
    assert_eq!(
        scalar_i64(
            &pool,
            "SELECT reserved_count FROM user_round_quota WHERE user_id = 2"
        )
        .await,
        3
    );
    assert_eq!(violations(&pool).await, Vec::<String>::new());
}

#[sqlx::test(migrations = "../../../../common/rust/migrations")]
async fn time_conflict_on_overlapping_class(pool: MySqlPool) {
    seed_small(&pool).await;
    confirmed_id(reserve(&pool, ids::user(2), ids::A, "k1").await);
    assert_rejected(
        reserve(&pool, ids::user(2), ids::B, "k2").await,
        Outcome::TimeConflict,
    );
    assert_eq!(reserved(&pool, ids::B).await, 0);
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
async fn not_open_before_open_time(pool: MySqlPool) {
    seed_small(&pool).await;
    sqlx::query("UPDATE rounds SET open_at = NOW(6) + INTERVAL 1 HOUR WHERE id = 1")
        .execute(&pool)
        .await
        .unwrap();
    assert_rejected(
        reserve(&pool, ids::user(2), ids::A, "k1").await,
        Outcome::NotOpen,
    );
    assert_eq!(reserved(&pool, ids::A).await, 0);
}

#[sqlx::test(migrations = "../../../../common/rust/migrations")]
async fn closed_after_close_time(pool: MySqlPool) {
    seed_small(&pool).await;
    sqlx::query("UPDATE rounds SET open_at = NOW(6) - INTERVAL 2 DAY, close_at = NOW(6) - INTERVAL 1 SECOND WHERE id = 1")
        .execute(&pool)
        .await
        .unwrap();
    assert_rejected(
        reserve(&pool, ids::user(2), ids::A, "k1").await,
        Outcome::Closed,
    );
    assert_eq!(reserved(&pool, ids::A).await, 0);
}

#[sqlx::test(migrations = "../../../../common/rust/migrations")]
async fn same_key_replays_the_confirmation(pool: MySqlPool) {
    seed_small(&pool).await;
    let first = confirmed_id(reserve(&pool, ids::user(2), ids::A, "k1").await);
    let second = reserve(&pool, ids::user(2), ids::A, "k1").await;
    assert!(
        matches!(second, Ok(ReserveResult::Confirmed { replayed: true, .. })),
        "{second:?}"
    );
    assert_eq!(confirmed_id(second), first);
    assert_eq!(reserved(&pool, ids::A).await, 1);
    assert_eq!(
        scalar_i64(
            &pool,
            "SELECT COUNT(*) FROM reservation_events WHERE user_id = 2"
        )
        .await,
        1
    );
    assert_eq!(violations(&pool).await, Vec::<String>::new());
}

#[sqlx::test(migrations = "../../../../common/rust/migrations")]
async fn same_key_for_another_class_is_rejected(pool: MySqlPool) {
    seed_small(&pool).await;
    confirmed_id(reserve(&pool, ids::user(2), ids::A, "k1").await);
    let result = reserve(&pool, ids::user(2), ids::C, "k1").await;
    assert!(
        matches!(result, Err(JudgeError::IdempotencyKeyReused)),
        "{result:?}"
    );
    assert_eq!(reserved(&pool, ids::C).await, 0);
    assert_eq!(violations(&pool).await, Vec::<String>::new());
}

#[sqlx::test(migrations = "../../../../common/rust/migrations")]
async fn same_key_from_another_user_is_independent(pool: MySqlPool) {
    seed_small(&pool).await;
    confirmed_id(reserve(&pool, ids::user(2), ids::A, "k1").await);
    let other = reserve(&pool, ids::user(3), ids::A, "k1").await;
    assert!(
        matches!(
            other,
            Ok(ReserveResult::Confirmed {
                replayed: false,
                ..
            })
        ),
        "{other:?}"
    );
    assert_eq!(reserved(&pool, ids::A).await, 2);
}

#[sqlx::test(migrations = "../../../../common/rust/migrations")]
async fn unknown_class_is_not_found(pool: MySqlPool) {
    seed_small(&pool).await;
    let result = judge(&pool)
        .reserve(&ReserveInput {
            complex_id: 1,
            user_id: 2,
            round_id: 1,
            class_id: 9999,
            idem_key: "k1".into(),
        })
        .await;
    assert!(matches!(result, Err(JudgeError::NotFound)), "{result:?}");
    // 반은 있지만 경로의 회차가 그 반의 회차가 아니다.
    let result = judge(&pool)
        .reserve(&ReserveInput {
            complex_id: 1,
            user_id: 2,
            round_id: 2,
            class_id: ids::A,
            idem_key: "k2".into(),
        })
        .await;
    assert!(matches!(result, Err(JudgeError::NotFound)), "{result:?}");
    assert_eq!(reserved(&pool, ids::A).await, 0);
}

#[sqlx::test(migrations = "../../../../common/rust/migrations")]
async fn class_of_another_complex_is_forbidden(pool: MySqlPool) {
    seed_small(&pool).await;
    // 단지 1의 사용자가 단지 2의 반을 예약하려 한다.
    let result = judge(&pool)
        .reserve(&ReserveInput {
            complex_id: 1,
            user_id: 2,
            round_id: 2,
            class_id: ids::X,
            idem_key: "k1".into(),
        })
        .await;
    assert!(matches!(result, Err(JudgeError::Forbidden)), "{result:?}");
    assert_eq!(reserved(&pool, ids::X).await, 0);
    assert_eq!(
        scalar_i64(&pool, "SELECT COUNT(*) FROM reservations").await,
        0
    );
}

#[sqlx::test(migrations = "../../../../common/rust/migrations")]
async fn classifies_duplicate_and_check_violations(pool: MySqlPool) {
    seed_small(&pool).await;
    let insert = "INSERT INTO reservations (complex_id, round_id, class_id, user_id, status, last_event_id) \
                  VALUES (1, 1, 1, 2, 'CONFIRMED', UUID_TO_BIN(UUID()))";
    sqlx::query(insert).execute(&pool).await.unwrap();
    let duplicate = sqlx::query(insert).execute(&pool).await.unwrap_err();
    assert_eq!(
        classify(&duplicate),
        DbFailure::Duplicate {
            index: "uq_reservations_class_user".to_string()
        }
    );

    let check = sqlx::query(
        "INSERT INTO user_round_quota (round_id, user_id, complex_id, reserved_count, max_count) VALUES (1, 2, 1, 4, 3)",
    )
    .execute(&pool)
    .await
    .unwrap_err();
    assert_eq!(
        classify(&check),
        DbFailure::CheckViolated {
            name: "ck_quota_within_max".to_string()
        }
    );

    let primary = sqlx::query("INSERT INTO complexes (id, name) VALUES (1, 'again')")
        .execute(&pool)
        .await
        .unwrap_err();
    assert_eq!(
        classify(&primary),
        DbFailure::Duplicate {
            index: "PRIMARY".to_string()
        }
    );
}

#[sqlx::test(migrations = "../../../../common/rust/migrations")]
async fn reserve_key_is_not_replayed_after_the_reservation_was_cancelled(pool: MySqlPool) {
    seed_small(&pool).await;
    let id = confirmed_id(reserve(&pool, ids::user(2), ids::A, "k1").await);
    let cancel = api::judge::CancelInput {
        complex_id: ids::COMPLEX_1,
        user_id: ids::user(2),
        reservation_id: id,
        idem_key: "c1".to_string(),
    };
    judge(&pool).cancel(&cancel).await.unwrap();
    // 이미 취소된 예약의 옛 키로 다시 요청하면 "확정"을 돌려주지 않는다. 사용자가 예약된 줄 알게 되기 때문이다.
    let result = reserve(&pool, ids::user(2), ids::A, "k1").await;
    assert!(
        matches!(result, Err(JudgeError::IdempotencyKeyReused)),
        "{result:?}"
    );
    assert_eq!(reserved(&pool, ids::A).await, 0);
    assert_eq!(violations(&pool).await, Vec::<String>::new());
}
