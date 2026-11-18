//! 가상 데이터 생성기의 통합 테스트.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use chrono::{TimeZone, Utc};
use domain::slot::Schedule;
use seeder::{SeedConfig, SeedError, SeedSummary, seed};
use sqlx::MySqlPool;

fn config() -> SeedConfig {
    SeedConfig {
        seed: 42,
        complexes: 2,
        users_per_complex: 100,
        courses_per_complex: 5,
        classes_per_complex: 10,
        instructors_per_complex: 4,
        class_capacity: 15,
        max_per_user: 3,
        target_month: "2026-12".to_string(),
        open_at: Utc.with_ymd_and_hms(2026, 11, 24, 0, 0, 0).unwrap(),
        close_at: Utc.with_ymd_and_hms(2026, 11, 30, 14, 59, 59).unwrap(),
        password: "test-password".to_string(),
        notices_per_complex: 3,
    }
}

async fn count(pool: &MySqlPool, table: &str) -> i64 {
    sqlx::query_scalar(&format!("SELECT COUNT(*) FROM {table}"))
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn class_shapes(pool: &MySqlPool) -> Vec<(u8, u8, u8, u32)> {
    sqlx::query_as("SELECT days_mask, start_block, block_count, capacity FROM classes ORDER BY id")
        .fetch_all(pool)
        .await
        .unwrap()
}

#[sqlx::test(migrations = "../../../migrations")]
async fn counts_match_config(pool: MySqlPool) {
    let summary = seed(&pool, &config(), false).await.unwrap();
    let slots_in_db = count(&pool, "class_slots").await as u64;
    assert_eq!(
        summary,
        SeedSummary {
            complexes: 2,
            users: 200,
            classes: 20,
            class_slots: slots_in_db,
            rounds: 2,
            seats: 300,
            notices: 6
        }
    );
    assert_eq!(count(&pool, "users").await, 200);
    assert_eq!(count(&pool, "classes").await, 20);
    assert_eq!(count(&pool, "rounds").await, 2);

    // 모든 반의 시간 칸 수가 도메인 계산과 같다.
    let rows: Vec<(u64, u8, u8, u8, i64)> = sqlx::query_as(
        "SELECT c.id, c.days_mask, c.start_block, c.block_count, COUNT(s.slot_id) \
         FROM classes c LEFT JOIN class_slots s ON s.class_id = c.id \
         GROUP BY c.id, c.days_mask, c.start_block, c.block_count",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(rows.len(), 20);
    for (id, days, start, len, slot_rows) in rows {
        let expected = Schedule::new(days, start, len).unwrap().slots().len() as i64;
        assert_eq!(slot_rows, expected, "class {id}");
    }

    // 강좌마다 반이 하나 이상 있다.
    let courses_without_class: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM courses co WHERE NOT EXISTS (SELECT 1 FROM classes c WHERE c.course_id = co.id)",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(courses_without_class, 0);
}

#[sqlx::test(migrations = "../../../migrations")]
async fn same_seed_same_data(pool: MySqlPool) {
    seed(&pool, &config(), false).await.unwrap();
    let first = class_shapes(&pool).await;
    seed(&pool, &config(), true).await.unwrap();
    let second = class_shapes(&pool).await;
    assert_eq!(first.len(), 20);
    assert_eq!(first, second);
}

#[sqlx::test(migrations = "../../../migrations")]
async fn refuses_non_empty_db(pool: MySqlPool) {
    seed(&pool, &config(), false).await.unwrap();
    let before = count(&pool, "users").await;
    let err = seed(&pool, &config(), false).await.unwrap_err();
    assert!(matches!(err, SeedError::NotEmpty), "{err:?}");
    assert_eq!(count(&pool, "users").await, before);
}

#[sqlx::test(migrations = "../../../migrations")]
async fn all_users_can_be_found_by_login_rule(pool: MySqlPool) {
    seed(&pool, &config(), false).await.unwrap();
    for complex in 1..=2u64 {
        for n in [1u64, 50, 100] {
            let login = format!("c{complex}_u{n}");
            let found: Option<(u64,)> =
                sqlx::query_as("SELECT complex_id FROM users WHERE login = ?")
                    .bind(&login)
                    .fetch_optional(&pool)
                    .await
                    .unwrap();
            assert_eq!(found, Some((complex,)), "{login}");
        }
        let per_complex: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM users WHERE complex_id = ?")
                .bind(complex)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(per_complex, 100);
    }
}

#[sqlx::test(migrations = "../../../migrations")]
async fn reset_clears_leftover_rows_even_when_complexes_is_empty(pool: MySqlPool) {
    // 단지는 없는데 다른 테이블에 행이 남은 상태.
    sqlx::query("INSERT INTO user_slots (round_id, user_id, slot_id, complex_id, class_id) VALUES (1, 1, 1, 1, 1)")
        .execute(&pool)
        .await
        .unwrap();
    seed(&pool, &config(), true).await.unwrap();
    assert_eq!(count(&pool, "user_slots").await, 0);
}

#[sqlx::test(migrations = "../../../migrations")]
async fn first_user_of_each_complex_is_admin(pool: MySqlPool) {
    seed(&pool, &config(), false).await.unwrap();
    let admins: Vec<(String,)> =
        sqlx::query_as("SELECT login FROM users WHERE is_admin = 1 ORDER BY id")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(admins, vec![("c1_u1".to_string(),), ("c2_u1".to_string(),)]);
}

#[sqlx::test(migrations = "../../../migrations")]
async fn notices_are_seeded(pool: MySqlPool) {
    let summary = seed(&pool, &config(), false).await.unwrap();
    assert_eq!(summary.notices, 6);
    let per_complex: Vec<(u64, i64)> = sqlx::query_as(
        "SELECT complex_id, COUNT(*) FROM notices GROUP BY complex_id ORDER BY complex_id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(per_complex, vec![(1, 3), (2, 3)]);
}

#[test]
fn validate_rejects_bad_config() {
    assert!(config().validate().is_ok());

    let mut c = config();
    c.class_capacity = 0;
    assert!(c.validate().is_err(), "정원 0");

    let mut c = config();
    c.users_per_complex = 0;
    assert!(c.validate().is_err(), "입주민 0");

    let mut c = config();
    c.close_at = c.open_at;
    assert!(c.validate().is_err(), "마감이 오픈과 같음");

    let mut c = config();
    c.target_month = "2026-13".to_string();
    assert!(c.validate().is_err(), "13월");

    let mut c = config();
    c.courses_per_complex = 11;
    assert!(c.validate().is_err(), "강좌 수가 반 수보다 많음");
}
