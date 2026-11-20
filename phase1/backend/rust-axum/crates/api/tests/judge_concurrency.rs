//! 판정의 동시 실행 테스트. 여러 요청이 같은 순간에 들어와도 불변 조건이 지켜지는지 본다.
//! 각 테스트는 끝에 정합성 검증 도구로 DB 전체를 확인한다.
//!
//! 모든 테스트를 두 판정 방식(`atomic`, `legacy`)으로 돈다. 본문은 방식을 인자로 받고,
//! 파일 끝의 `for_both_modes!`가 `atomic::이름`, `legacy::이름` 테스트를 만든다.
//! `legacy`는 잠금 읽기가 넓어 교착이 흔하다. 그래서 `legacy`에서는 정원·중복·상한을 단언하고,
//! `BUSY`의 수 자체는 단언하지 않는다.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use api::JudgeMode;
use api::judge::{CancelInput, CancelResult, Judge, JudgeError, ReserveInput, ReserveResult};
use common::{ids, scalar_i64, seed_small, violations, wide_pool};
use domain::Outcome;
use sqlx::MySqlPool;
use tokio::task::JoinSet;

/// 동시 요청이 연결을 기다리느라 줄 서지 않도록 넉넉한 연결 수.
const CONNECTIONS: u32 = 40;
const MAX_RETRIES: u32 = 2;

type ReserveOutcome = Result<ReserveResult, JudgeError>;

fn reserve_input(user_id: u64, class_id: u64, key: String) -> ReserveInput {
    ReserveInput {
        complex_id: ids::COMPLEX_1,
        user_id,
        round_id: ids::ROUND_1,
        class_id,
        idem_key: key,
    }
}

fn judge(pool: &MySqlPool, mode: JudgeMode) -> Judge {
    Judge::new(pool.clone(), MAX_RETRIES).with_mode(mode)
}

/// 요청들을 한꺼번에 보내고 결과를 모은다.
async fn reserve_all(
    pool: &MySqlPool,
    mode: JudgeMode,
    requests: Vec<ReserveInput>,
) -> Vec<ReserveOutcome> {
    let mut set = JoinSet::new();
    for input in requests {
        let judge = judge(pool, mode);
        set.spawn(async move { judge.reserve(&input).await });
    }
    let mut results = Vec::new();
    while let Some(joined) = set.join_next().await {
        results.push(joined.unwrap());
    }
    results
}

fn any_busy(results: &[ReserveOutcome]) -> bool {
    results.iter().any(|r| matches!(r, Err(JudgeError::Busy)))
}

fn confirmed(results: &[ReserveOutcome]) -> Vec<u64> {
    results
        .iter()
        .filter_map(|r| match r {
            Ok(ReserveResult::Confirmed { reservation_id, .. }) => Some(*reservation_id),
            _ => None,
        })
        .collect()
}

/// 확정이 아닌 결과는 모두 허용된 종류(주어진 거절 또는 `Busy`)여야 한다.
fn assert_others_are(results: &[ReserveOutcome], allowed: &[Outcome]) {
    for result in results {
        match result {
            Ok(ReserveResult::Confirmed { .. }) | Err(JudgeError::Busy) => {}
            Ok(ReserveResult::Rejected(outcome)) if allowed.contains(outcome) => {}
            other => panic!("예상하지 못한 결과: {other:?}"),
        }
    }
}

async fn reserved(pool: &MySqlPool, class_id: u64) -> i64 {
    scalar_i64(
        pool,
        &format!("SELECT reserved FROM classes WHERE id = {class_id}"),
    )
    .await
}

async fn confirmed_rows(pool: &MySqlPool, class_id: u64) -> i64 {
    scalar_i64(
        pool,
        &format!(
            "SELECT COUNT(*) FROM reservations WHERE class_id = {class_id} AND status = 'CONFIRMED'"
        ),
    )
    .await
}

async fn last_seat_goes_to_exactly_one_of_many(pool: MySqlPool, mode: JudgeMode) {
    seed_small(&pool).await;
    let pool = wide_pool(&pool, CONNECTIONS).await;
    let requests = (2..=26)
        .map(|n| reserve_input(ids::user(n), ids::F, format!("k{n}")))
        .collect();
    let results = reserve_all(&pool, mode, requests).await;

    assert_eq!(confirmed(&results).len(), 1, "{results:?}");
    assert_others_are(&results, &[Outcome::SoldOut]);
    assert_eq!(reserved(&pool, ids::F).await, 1);
    assert_eq!(confirmed_rows(&pool, ids::F).await, 1);
    assert_eq!(violations(&pool).await, Vec::<String>::new());
}

async fn same_user_concurrent_requests_confirm_once(pool: MySqlPool, mode: JudgeMode) {
    seed_small(&pool).await;
    let pool = wide_pool(&pool, CONNECTIONS).await;
    let requests = (0..10)
        .map(|i| reserve_input(ids::user(2), ids::A, format!("k{i}")))
        .collect();
    let results = reserve_all(&pool, mode, requests).await;

    assert_others_are(&results, &[Outcome::Duplicate]);
    let confirmed_count = confirmed(&results).len() as i64;
    match mode {
        JudgeMode::Atomic => assert_eq!(confirmed_count, 1, "{results:?}"),
        // legacy: 모두 교착으로 재시도를 다 쓰면 확정이 없을 수 있다. 두 번 확정되는 일은 없다.
        JudgeMode::Legacy => {
            assert!(confirmed_count <= 1, "{results:?}");
            if !any_busy(&results) {
                assert_eq!(confirmed_count, 1, "{results:?}");
            }
        }
    }
    assert_eq!(reserved(&pool, ids::A).await, confirmed_count);
    assert_eq!(violations(&pool).await, Vec::<String>::new());
}

async fn same_key_concurrent_requests_share_one_reservation(pool: MySqlPool, mode: JudgeMode) {
    seed_small(&pool).await;
    let pool = wide_pool(&pool, CONNECTIONS).await;
    let requests = (0..10)
        .map(|_| reserve_input(ids::user(2), ids::A, "same-key".to_string()))
        .collect();
    let results = reserve_all(&pool, mode, requests).await;

    let ids_confirmed = confirmed(&results);
    assert!(!ids_confirmed.is_empty(), "{results:?}");
    assert!(
        ids_confirmed.iter().all(|id| *id == ids_confirmed[0]),
        "{results:?}"
    );
    // 같은 키의 요청은 확정을 다시 돌려받거나, 재시도 한도를 넘겨 Busy가 된다. 다른 거절은 없다.
    assert_others_are(&results, &[]);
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

async fn same_key_on_the_last_seat_is_never_told_sold_out(pool: MySqlPool, mode: JudgeMode) {
    seed_small(&pool).await;
    let pool = wide_pool(&pool, CONNECTIONS).await;
    // 정원 1짜리 반에서 같은 요청을 연타한 경우. 첫 요청이 자리를 잡으면 나머지도 같은 확정을 돌려받아야 한다.
    let requests = (0..10)
        .map(|_| reserve_input(ids::user(2), ids::F, "double-click".to_string()))
        .collect();
    let results = reserve_all(&pool, mode, requests).await;

    let ids_confirmed = confirmed(&results);
    assert!(!ids_confirmed.is_empty(), "{results:?}");
    assert!(
        ids_confirmed.iter().all(|id| *id == ids_confirmed[0]),
        "{results:?}"
    );
    assert_others_are(&results, &[]);
    assert_eq!(reserved(&pool, ids::F).await, 1);
    assert_eq!(violations(&pool).await, Vec::<String>::new());
}

async fn limit_holds_under_concurrency(pool: MySqlPool, mode: JudgeMode) {
    seed_small(&pool).await;
    let pool = wide_pool(&pool, CONNECTIONS).await;
    // 서로 겹치지 않는 반 네 개. 상한은 3이다.
    let classes = [ids::A, ids::C, ids::D, ids::E];
    let requests = classes
        .iter()
        .map(|class| reserve_input(ids::user(2), *class, format!("k{class}")))
        .collect();
    let results = reserve_all(&pool, mode, requests).await;

    assert_others_are(&results, &[Outcome::LimitExceeded]);
    let confirmed_count = confirmed(&results).len() as i64;
    assert!(confirmed_count <= 3, "{results:?}");
    assert_eq!(
        scalar_i64(
            &pool,
            "SELECT COUNT(*) FROM reservations WHERE user_id = 2 AND status = 'CONFIRMED'"
        )
        .await,
        confirmed_count
    );
    // Busy가 없었다면 정확히 3개가 확정된다.
    if !any_busy(&results) {
        assert_eq!(confirmed_count, 3, "{results:?}");
    }
    assert_eq!(violations(&pool).await, Vec::<String>::new());
}

async fn time_conflict_holds_under_concurrency(pool: MySqlPool, mode: JudgeMode) {
    seed_small(&pool).await;
    let pool = wide_pool(&pool, CONNECTIONS).await;
    // A와 B는 시간이 겹친다. 여러 번 반복해 경쟁 순서를 바꿔 본다.
    for round in 0..5u64 {
        let user = ids::user(2 + round);
        let requests = vec![
            reserve_input(user, ids::A, format!("a{round}")),
            reserve_input(user, ids::B, format!("b{round}")),
        ];
        let results = reserve_all(&pool, mode, requests).await;
        assert_others_are(&results, &[Outcome::TimeConflict, Outcome::SoldOut]);
        let confirmed_count = scalar_i64(
            &pool,
            &format!(
                "SELECT COUNT(*) FROM reservations WHERE user_id = {user} AND status = 'CONFIRMED'"
            ),
        )
        .await;
        assert!(confirmed_count <= 1, "사용자 {user}: {results:?}");
    }
    assert_eq!(violations(&pool).await, Vec::<String>::new());
}

async fn cancel_racing_with_reserve_never_loses_or_duplicates_a_seat(
    pool: MySqlPool,
    mode: JudgeMode,
) {
    seed_small(&pool).await;
    let pool = wide_pool(&pool, CONNECTIONS).await;
    let judge = judge(&pool, mode);
    let holder = ids::user(2);
    let Ok(ReserveResult::Confirmed { reservation_id, .. }) = judge
        .reserve(&reserve_input(holder, ids::F, "hold".to_string()))
        .await
    else {
        panic!("첫 예약은 확정이어야 한다");
    };

    // 정원 1짜리 반: 가진 사람이 취소하는 동안 아홉 명이 예약을 시도한다.
    let mut set = JoinSet::new();
    let canceller = judge.clone();
    set.spawn(async move {
        let input = CancelInput {
            complex_id: ids::COMPLEX_1,
            user_id: holder,
            reservation_id,
            idem_key: "c".into(),
        };
        let result = canceller.cancel(&input).await;
        assert!(
            matches!(
                result,
                Ok(CancelResult::Cancelled { .. }) | Err(JudgeError::Busy)
            ),
            "{result:?}"
        );
    });
    for n in 3..=11 {
        let judge = judge.clone();
        set.spawn(async move {
            let result = judge
                .reserve(&reserve_input(ids::user(n), ids::F, format!("k{n}")))
                .await;
            match result {
                Ok(ReserveResult::Confirmed { .. })
                | Ok(ReserveResult::Rejected(Outcome::SoldOut))
                | Err(JudgeError::Busy) => {}
                other => panic!("예상하지 못한 결과: {other:?}"),
            }
        });
    }
    while let Some(joined) = set.join_next().await {
        joined.unwrap();
    }

    let seats = reserved(&pool, ids::F).await;
    assert!((0..=1).contains(&seats), "reserved = {seats}");
    assert_eq!(confirmed_rows(&pool, ids::F).await, seats);
    assert_eq!(violations(&pool).await, Vec::<String>::new());
}

/// 초깃값이 고정된 간단한 난수(테스트를 재현할 수 있게).
struct Lcg(u64);

impl Lcg {
    fn next(&mut self, bound: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) % bound
    }
}

async fn random_storm_keeps_invariants(pool: MySqlPool, mode: JudgeMode) {
    const OPERATIONS: u64 = 600;
    const BATCH: u64 = 20;
    const USERS: u64 = 29; // 사용자 2~30
    const CLASSES: [u64; 6] = [ids::A, ids::B, ids::C, ids::D, ids::E, ids::F];

    seed_small(&pool).await;
    let pool = wide_pool(&pool, CONNECTIONS).await;
    let mut rng = Lcg(42);
    let mut busy = 0u64;
    let mut confirmed_total = 0u64;
    let mut cancelled_total = 0u64;

    for batch in 0..OPERATIONS / BATCH {
        let mut set = JoinSet::new();
        for i in 0..BATCH {
            let user = ids::user(2 + rng.next(USERS));
            let class = CLASSES[rng.next(CLASSES.len() as u64) as usize];
            let cancel_instead = rng.next(3) == 0;
            let key = format!("op-{batch}-{i}");
            let judge = judge(&pool, mode);
            let pool = pool.clone();
            set.spawn(async move {
                if cancel_instead {
                    let existing: Option<u64> = sqlx::query_scalar(
                        "SELECT id FROM reservations WHERE class_id = ? AND user_id = ?",
                    )
                    .bind(class)
                    .bind(user)
                    .fetch_optional(&pool)
                    .await
                    .unwrap();
                    if let Some(reservation_id) = existing {
                        let input = CancelInput {
                            complex_id: ids::COMPLEX_1,
                            user_id: user,
                            reservation_id,
                            idem_key: key,
                        };
                        return match judge.cancel(&input).await {
                            Ok(CancelResult::Cancelled { replayed: false }) => "cancelled",
                            Ok(_) => "noop",
                            Err(JudgeError::Busy) => "busy",
                            Err(other) => panic!("취소에서 예상하지 못한 오류: {other:?}"),
                        };
                    }
                }
                match judge.reserve(&reserve_input(user, class, key)).await {
                    Ok(ReserveResult::Confirmed { .. }) => "confirmed",
                    Ok(ReserveResult::Rejected(_)) => "rejected",
                    Err(JudgeError::Busy) => "busy",
                    Err(other) => panic!("예약에서 예상하지 못한 오류: {other:?}"),
                }
            });
        }
        while let Some(joined) = set.join_next().await {
            match joined.unwrap() {
                "busy" => busy += 1,
                "confirmed" => confirmed_total += 1,
                "cancelled" => cancelled_total += 1,
                _ => {}
            }
        }
    }

    println!("무작위 {OPERATIONS}건: 확정 {confirmed_total}, 취소 {cancelled_total}, BUSY {busy}");
    assert!(
        confirmed_total > 0 && cancelled_total > 0,
        "확정과 취소가 모두 일어나야 의미가 있다"
    );
    assert_eq!(violations(&pool).await, Vec::<String>::new());
    // 마지막 상태: 확정 수 = 확정 − 취소.
    let still_confirmed = scalar_i64(
        &pool,
        "SELECT COUNT(*) FROM reservations WHERE status = 'CONFIRMED'",
    )
    .await;
    assert_eq!(still_confirmed as u64, confirmed_total - cancelled_total);
}

/// 반의 행 잠금을 잡아 둔다. 판정 요청은 좌석 갱신에서 이 잠금을 기다리게 된다.
async fn hold_class_lock(
    pool: &MySqlPool,
    class_id: u64,
) -> sqlx::Transaction<'static, sqlx::MySql> {
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("UPDATE classes SET reserved = reserved WHERE id = ?")
        .bind(class_id)
        .execute(&mut *tx)
        .await
        .unwrap();
    tx
}

/// 기다리는 요청이 잠금 앞에 도착할 시간.
async fn let_requests_queue() {
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
}

async fn same_key_requests_that_both_passed_the_idempotency_check_share_one_reservation(
    pool: MySqlPool,
    mode: JudgeMode,
) {
    seed_small(&pool).await;
    let pool = wide_pool(&pool, CONNECTIONS).await;
    for (class, user) in [(ids::A, ids::user(2)), (ids::F, ids::user(3))] {
        // 두 요청이 모두 멱등 확인을 통과한 뒤 좌석 갱신에서 기다리게 만든다.
        let hold = hold_class_lock(&pool, class).await;
        let mut set = JoinSet::new();
        for _ in 0..2 {
            let judge = judge(&pool, mode);
            let input = reserve_input(user, class, "same".to_string());
            set.spawn(async move { judge.reserve(&input).await });
        }
        let_requests_queue().await;
        hold.rollback().await.unwrap();

        let mut results = Vec::new();
        while let Some(joined) = set.join_next().await {
            results.push(joined.unwrap());
        }
        let ids_confirmed = confirmed(&results);
        assert_eq!(ids_confirmed.len(), 2, "반 {class}: {results:?}");
        assert_eq!(ids_confirmed[0], ids_confirmed[1]);
        assert_eq!(reserved(&pool, class).await, 1);
    }
    assert_eq!(violations(&pool).await, Vec::<String>::new());
}

async fn round_closing_while_waiting_for_the_seat_lock_is_closed(pool: MySqlPool, mode: JudgeMode) {
    seed_small(&pool).await;
    let pool = wide_pool(&pool, CONNECTIONS).await;
    let hold = hold_class_lock(&pool, ids::A).await;
    // 마감이 곧 온다. 요청은 마감 전에 도착하지만, 좌석 잠금을 기다리는 동안 마감 시각이 지난다.
    sqlx::query("UPDATE rounds SET close_at = NOW(6) + INTERVAL 150000 MICROSECOND WHERE id = 1")
        .execute(&pool)
        .await
        .unwrap();
    let judge = judge(&pool, mode);
    let waiting = tokio::spawn(async move {
        judge
            .reserve(&reserve_input(ids::user(2), ids::A, "k1".to_string()))
            .await
    });
    let_requests_queue().await;
    hold.rollback().await.unwrap();

    let result = waiting.await.unwrap();
    assert!(
        matches!(result, Ok(ReserveResult::Rejected(Outcome::Closed))),
        "{result:?}"
    );
    assert_eq!(reserved(&pool, ids::A).await, 0);
    assert_eq!(violations(&pool).await, Vec::<String>::new());
}

async fn different_classes_do_not_deadlock_each_other(pool: MySqlPool, mode: JudgeMode) {
    seed_small(&pool).await;
    let pool = wide_pool(&pool, CONNECTIONS).await;
    // 예약 테이블이 비어 있는 오픈 직후와 같은 상태에서, 서로 다른 반에 요청이 동시에 들어온다.
    // atomic: 재시도 없이도 교착으로 실패하는 요청이 없어야 한다.
    // legacy: 없는 행을 잠금 읽기로 찾으므로 색인의 빈 구간이 잠겨 교착이 난다(이 방식의 비용이다).
    //         교착은 BUSY로 끝나고 불변 조건은 지켜져야 한다.
    let classes = [ids::A, ids::C, ids::D, ids::E, ids::F];
    for round in 0..4u64 {
        let mut set = JoinSet::new();
        for n in 0..25u64 {
            let judge = Judge::new(pool.clone(), 0).with_mode(mode);
            let class = classes[(n % classes.len() as u64) as usize];
            let input = reserve_input(ids::user(2 + n), class, format!("r{round}-{n}"));
            set.spawn(async move { judge.reserve(&input).await });
        }
        while let Some(joined) = set.join_next().await {
            let result = joined.unwrap();
            match mode {
                JudgeMode::Atomic => {
                    assert!(
                        !matches!(result, Err(JudgeError::Busy)),
                        "교착으로 실패: {result:?}"
                    );
                    assert!(result.is_ok(), "{result:?}");
                }
                JudgeMode::Legacy => assert!(
                    result.is_ok() || matches!(result, Err(JudgeError::Busy)),
                    "{result:?}"
                ),
            }
        }
        assert_eq!(violations(&pool).await, Vec::<String>::new());
        sqlx::query("DELETE FROM user_slots")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM user_round_quota")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM reservation_events")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM reservations")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("UPDATE classes SET reserved = 0")
            .execute(&pool)
            .await
            .unwrap();
    }
}

async fn concurrent_cancels_return_the_seat_once(pool: MySqlPool, mode: JudgeMode) {
    seed_small(&pool).await;
    let pool = wide_pool(&pool, CONNECTIONS).await;
    let judge = judge(&pool, mode);
    judge
        .reserve(&reserve_input(ids::user(3), ids::A, "other".to_string()))
        .await
        .unwrap();
    let Ok(ReserveResult::Confirmed { reservation_id, .. }) = judge
        .reserve(&reserve_input(ids::user(2), ids::A, "mine".to_string()))
        .await
    else {
        panic!("확정이어야 한다");
    };
    let mut set = JoinSet::new();
    for i in 0..8 {
        let judge = judge.clone();
        // 절반은 같은 키, 절반은 서로 다른 키.
        let key = if i % 2 == 0 {
            "same".to_string()
        } else {
            format!("k{i}")
        };
        set.spawn(async move {
            let input = CancelInput {
                complex_id: ids::COMPLEX_1,
                user_id: ids::user(2),
                reservation_id,
                idem_key: key,
            };
            judge.cancel(&input).await
        });
    }
    while let Some(joined) = set.join_next().await {
        let result = joined.unwrap();
        assert!(
            matches!(
                result,
                Ok(CancelResult::Cancelled { .. }) | Err(JudgeError::Busy)
            ),
            "{result:?}"
        );
    }
    assert_eq!(reserved(&pool, ids::A).await, 1);
    assert_eq!(violations(&pool).await, Vec::<String>::new());
}

/// 본문 함수마다 두 방식의 테스트를 만든다: `atomic::이름`, `legacy::이름`.
macro_rules! for_both_modes {
    ($($name:ident),* $(,)?) => {
        mod atomic {
            use super::*;
            $(
                #[sqlx::test(migrations = "../../../migrations")]
                async fn $name(pool: MySqlPool) {
                    super::$name(pool, JudgeMode::Atomic).await;
                }
            )*
        }
        mod legacy {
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
    last_seat_goes_to_exactly_one_of_many,
    same_user_concurrent_requests_confirm_once,
    same_key_concurrent_requests_share_one_reservation,
    same_key_on_the_last_seat_is_never_told_sold_out,
    limit_holds_under_concurrency,
    time_conflict_holds_under_concurrency,
    cancel_racing_with_reserve_never_loses_or_duplicates_a_seat,
    random_storm_keeps_invariants,
    same_key_requests_that_both_passed_the_idempotency_check_share_one_reservation,
    round_closing_while_waiting_for_the_seat_lock_is_closed,
    different_classes_do_not_deadlock_each_other,
    concurrent_cancels_return_the_seat_once,
);
