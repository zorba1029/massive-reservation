//! 세고 나서 넣는 판정(`JUDGE=legacy`): 응답 종류별 결과와, 거절 뒤에 아무것도 남지 않는지.
//! 비교용으로 일부러 넣은 경로지만 불변 조건(정원, 중복, 상한, 시간 겹침, 멱등)은 지켜야 한다.
//!
//! 파일 끝에는 단지서버를 흉내 낸 지연(`UPSTREAM_DELAY_MS`, `UPSTREAM_IN_TX`)의 테스트가 있다.
//! 이 테스트들은 두 판정 방식으로 돈다(`upstream_atomic::이름`, `upstream_legacy::이름`).
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use api::JudgeMode;
use std::time::{Duration, Instant};

use api::judge::{CancelInput, Judge, JudgeError, ReserveInput, ReserveResult, Upstream};
use common::{ids, scalar_i64, seed_small, violations, wide_pool};
use domain::Outcome;
use sqlx::MySqlPool;

fn input(user_id: u64, class_id: u64, key: &str) -> ReserveInput {
    ReserveInput {
        complex_id: ids::COMPLEX_1,
        user_id,
        round_id: ids::ROUND_1,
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
    common::judge(pool, JudgeMode::Legacy)
        .reserve(&input(user_id, class_id, key))
        .await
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

/// 사용자 한 명이 남긴 것: (예약 행, 확정 행, 상한 계수, 시간 칸, 이벤트).
async fn traces_of(pool: &MySqlPool, user_id: u64) -> [i64; 5] {
    [
        scalar_i64(
            pool,
            &format!("SELECT COUNT(*) FROM reservations WHERE user_id = {user_id}"),
        )
        .await,
        scalar_i64(
            pool,
            &format!(
                "SELECT COUNT(*) FROM reservations WHERE user_id = {user_id} AND status = 'CONFIRMED'"
            ),
        )
        .await,
        scalar_i64(
            pool,
            &format!(
                "SELECT COALESCE(SUM(reserved_count), 0) FROM user_round_quota WHERE user_id = {user_id}"
            ),
        )
        .await,
        scalar_i64(
            pool,
            &format!("SELECT COUNT(*) FROM user_slots WHERE user_id = {user_id}"),
        )
        .await,
        scalar_i64(
            pool,
            &format!("SELECT COUNT(*) FROM reservation_events WHERE user_id = {user_id}"),
        )
        .await,
    ]
}

#[sqlx::test(migrations = "../../../migrations")]
async fn confirms_and_updates_all_counters(pool: MySqlPool) {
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
    confirmed_id(result);

    assert_eq!(reserved(&pool, ids::A).await, 1);
    let class_slots =
        scalar_i64(&pool, "SELECT COUNT(*) FROM class_slots WHERE class_id = 1").await;
    // 예약 행 1, 확정 1, 상한 계수 1, 시간 칸은 그 반의 칸 수만큼, 이벤트 1.
    assert_eq!(
        traces_of(&pool, ids::user(2)).await,
        [1, 1, 1, class_slots, 1]
    );
    assert_eq!(
        scalar_i64(&pool, "SELECT COUNT(*) FROM reservations r JOIN reservation_events e ON e.event_id = r.last_event_id WHERE r.user_id = 2 AND e.idem_key = 'k1'").await,
        1
    );
    assert_eq!(violations(&pool).await, Vec::<String>::new());
}

#[sqlx::test(migrations = "../../../migrations")]
async fn sold_out_when_full(pool: MySqlPool) {
    seed_small(&pool).await;
    confirmed_id(reserve(&pool, ids::user(2), ids::F, "k1").await);
    assert_rejected(
        reserve(&pool, ids::user(3), ids::F, "k2").await,
        Outcome::SoldOut,
    );
    assert_eq!(reserved(&pool, ids::F).await, 1);
    assert_eq!(traces_of(&pool, ids::user(3)).await, [0; 5]);
    assert_eq!(violations(&pool).await, Vec::<String>::new());
}

#[sqlx::test(migrations = "../../../migrations")]
async fn duplicate_for_the_same_class(pool: MySqlPool) {
    seed_small(&pool).await;
    confirmed_id(reserve(&pool, ids::user(2), ids::A, "k1").await);
    let before = traces_of(&pool, ids::user(2)).await;
    assert_rejected(
        reserve(&pool, ids::user(2), ids::A, "k2").await,
        Outcome::Duplicate,
    );
    assert_eq!(reserved(&pool, ids::A).await, 1);
    assert_eq!(traces_of(&pool, ids::user(2)).await, before);
    assert_eq!(violations(&pool).await, Vec::<String>::new());
}

#[sqlx::test(migrations = "../../../migrations")]
async fn limit_exceeded_at_the_fourth_class(pool: MySqlPool) {
    seed_small(&pool).await;
    for (class, key) in [(ids::C, "k1"), (ids::D, "k2"), (ids::E, "k3")] {
        confirmed_id(reserve(&pool, ids::user(2), class, key).await);
    }
    let before = traces_of(&pool, ids::user(2)).await;
    assert_rejected(
        reserve(&pool, ids::user(2), ids::A, "k4").await,
        Outcome::LimitExceeded,
    );
    assert_eq!(reserved(&pool, ids::A).await, 0);
    assert_eq!(traces_of(&pool, ids::user(2)).await, before);
    assert_eq!(violations(&pool).await, Vec::<String>::new());
}

#[sqlx::test(migrations = "../../../migrations")]
async fn time_conflict_for_overlapping_classes(pool: MySqlPool) {
    seed_small(&pool).await;
    confirmed_id(reserve(&pool, ids::user(2), ids::A, "k1").await);
    let before = traces_of(&pool, ids::user(2)).await;
    assert_rejected(
        reserve(&pool, ids::user(2), ids::B, "k2").await,
        Outcome::TimeConflict,
    );
    assert_eq!(reserved(&pool, ids::B).await, 0);
    assert_eq!(traces_of(&pool, ids::user(2)).await, before);
    assert_eq!(violations(&pool).await, Vec::<String>::new());
}

#[sqlx::test(migrations = "../../../migrations")]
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
    assert_eq!(traces_of(&pool, ids::user(2)).await, [0; 5]);
}

#[sqlx::test(migrations = "../../../migrations")]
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
    assert_eq!(traces_of(&pool, ids::user(2)).await, [0; 5]);
}

#[sqlx::test(migrations = "../../../migrations")]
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
    assert_eq!(traces_of(&pool, ids::user(2)).await[4], 1);
    assert_eq!(violations(&pool).await, Vec::<String>::new());
}

#[sqlx::test(migrations = "../../../migrations")]
async fn same_key_for_another_class_is_reused_error(pool: MySqlPool) {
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

#[sqlx::test(migrations = "../../../migrations")]
async fn reserve_again_after_cancel_reuses_the_row(pool: MySqlPool) {
    seed_small(&pool).await;
    let judge = common::judge(&pool, JudgeMode::Legacy);
    let id = confirmed_id(reserve(&pool, ids::user(2), ids::A, "k1").await);
    judge
        .cancel(&CancelInput {
            complex_id: ids::COMPLEX_1,
            user_id: ids::user(2),
            reservation_id: id,
            idem_key: "c1".to_string(),
        })
        .await
        .unwrap();
    assert_eq!(reserved(&pool, ids::A).await, 0);

    let again = confirmed_id(reserve(&pool, ids::user(2), ids::A, "k2").await);
    assert_eq!(again, id, "취소된 행을 다시 쓴다");
    assert_eq!(reserved(&pool, ids::A).await, 1);
    // 예약 행은 그대로 1개, 확정 1, 상한 계수 1.
    assert_eq!(traces_of(&pool, ids::user(2)).await[..3], [1, 1, 1]);
    assert_eq!(violations(&pool).await, Vec::<String>::new());
}

// ---- 단지서버를 흉내 낸 지연 ----

fn delayed(pool: &MySqlPool, mode: JudgeMode, delay_ms: u64, in_tx: bool) -> Judge {
    common::judge(pool, mode).with_upstream(Upstream {
        delay: Duration::from_millis(delay_ms),
        in_tx,
    })
}

/// 판정 중인 요청이 앞부분을 지나 지연에 들어갈 시간.
const SETTLE: Duration = Duration::from_millis(50);

async fn in_tx_delay_holds_the_connection(pool: MySqlPool, mode: JudgeMode) {
    seed_small(&pool).await;
    let pool = wide_pool(&pool, 1).await;
    let judge = delayed(&pool, mode, 300, true);
    let running =
        tokio::spawn(async move { judge.reserve(&input(ids::user(2), ids::A, "k1")).await });
    tokio::time::sleep(SETTLE).await;
    // 연결이 하나뿐인 풀: 판정이 트랜잭션을 쥔 채 기다리므로 남는 연결이 없다.
    assert!(
        pool.try_acquire().is_none(),
        "지연 중에는 연결을 쥐고 있어야 한다"
    );
    confirmed_id(running.await.unwrap());
    // sqlx는 연결을 별도 작업에서 풀로 돌려주므로 잠깐 기다려 얻는다.
    let back = tokio::time::timeout(Duration::from_millis(500), pool.acquire()).await;
    assert!(
        back.is_ok_and(|conn| conn.is_ok()),
        "판정이 끝나면 연결을 돌려준다"
    );
}

async fn after_commit_delay_releases_the_connection(pool: MySqlPool, mode: JudgeMode) {
    seed_small(&pool).await;
    let pool = wide_pool(&pool, 1).await;
    let judge = delayed(&pool, mode, 300, false);
    let started = Instant::now();
    let running =
        tokio::spawn(async move { judge.reserve(&input(ids::user(2), ids::A, "k1")).await });
    tokio::time::sleep(SETTLE).await;
    {
        // 커밋 뒤에 기다리므로 연결은 이미 돌아왔고, 확정은 DB에 있다.
        let mut conn = pool
            .try_acquire()
            .expect("커밋 뒤의 지연 중에는 연결이 남아 있어야 한다");
        let confirmed: i64 = sqlx::query_scalar(
            "SELECT CAST(COUNT(*) AS SIGNED) FROM reservations WHERE user_id = 2 AND status = 'CONFIRMED'",
        )
        .fetch_one(&mut *conn)
        .await
        .unwrap();
        assert_eq!(confirmed, 1);
    }
    confirmed_id(running.await.unwrap());
    assert!(
        started.elapsed() >= Duration::from_millis(300),
        "응답은 지연이 지난 뒤에 온다: {:?}",
        started.elapsed()
    );
}

async fn rejections_are_not_delayed(pool: MySqlPool, mode: JudgeMode) {
    seed_small(&pool).await;
    confirmed_id(
        common::judge(&pool, mode)
            .reserve(&input(ids::user(2), ids::F, "k1"))
            .await,
    );
    for in_tx in [true, false] {
        let judge = delayed(&pool, mode, 500, in_tx);
        let started = Instant::now();
        let result = judge
            .reserve(&input(ids::user(3), ids::F, &format!("k-{in_tx}")))
            .await;
        assert_rejected(result, Outcome::SoldOut);
        assert!(
            started.elapsed() < Duration::from_millis(200),
            "거절에는 지연이 없다(in_tx = {in_tx}): {:?}",
            started.elapsed()
        );
    }
}

async fn caller_gives_up_but_the_confirmation_stands(pool: MySqlPool, mode: JudgeMode) {
    seed_small(&pool).await;
    let judge = delayed(&pool, mode, 500, true);
    // 호출자는 100ms만 기다리고 포기한다. 판정은 별도 작업에서 계속된다(서버가 처리를 이어 간다).
    let worker = judge.clone();
    let running =
        tokio::spawn(async move { worker.reserve(&input(ids::user(2), ids::A, "k1")).await });
    let waited = tokio::time::timeout(Duration::from_millis(100), running).await;
    assert!(waited.is_err(), "100ms 안에 끝나면 안 된다");

    tokio::time::sleep(Duration::from_secs(1)).await;
    let again = judge.reserve(&input(ids::user(2), ids::A, "k1")).await;
    assert!(
        matches!(again, Ok(ReserveResult::Confirmed { replayed: true, .. })),
        "같은 키로 다시 부르면 이전 확정을 돌려준다: {again:?}"
    );
    assert_eq!(reserved(&pool, ids::A).await, 1);
    assert_eq!(violations(&pool).await, Vec::<String>::new());
}

/// 본문 함수마다 두 판정 방식의 테스트를 만든다.
macro_rules! for_both_modes {
    ($($name:ident),* $(,)?) => {
        mod upstream_atomic {
            use super::*;
            $(
                #[sqlx::test(migrations = "../../../migrations")]
                async fn $name(pool: MySqlPool) {
                    super::$name(pool, JudgeMode::Atomic).await;
                }
            )*
        }
        mod upstream_legacy {
            use super::*;
            $(
                #[sqlx::test(migrations = "../../../migrations")]
                async fn $name(pool: MySqlPool) {
                    super::$name(pool, JudgeMode::Legacy).await;
                }
            )*
        }
    };
}

for_both_modes!(
    in_tx_delay_holds_the_connection,
    after_commit_delay_releases_the_connection,
    rejections_are_not_delayed,
    caller_gives_up_but_the_confirmation_stands,
);
