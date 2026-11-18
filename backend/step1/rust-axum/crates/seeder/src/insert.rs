//! 생성한 가상 데이터를 DB에 넣는다.

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use domain::slot::ScheduleError;
use serde::Serialize;
use sqlx::{MySql, MySqlPool, QueryBuilder, Transaction};
use thiserror::Error;

use crate::config::{ConfigError, SeedConfig};
use crate::generate::{Generated, generate};

/// 한 번의 INSERT에 넣는 행 수.
const CHUNK_ROWS: usize = 1000;

/// `--reset`이 비우는 테이블 전체.
const ALL_TABLES: [&str; 13] = [
    "visits",
    "notices",
    "user_slots",
    "user_round_quota",
    "reservation_events",
    "reservations",
    "class_slots",
    "classes",
    "rounds",
    "instructors",
    "courses",
    "users",
    "complexes",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct SeedSummary {
    pub complexes: u64,
    pub users: u64,
    pub classes: u64,
    pub class_slots: u64,
    pub rounds: u64,
    /// 전체 좌석 수(반 수 × 정원).
    pub seats: u64,
    pub notices: u64,
}

#[derive(Debug, Error)]
pub enum SeedError {
    #[error("database is not empty; pass --reset")]
    NotEmpty,
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error("일정을 만들 수 없다: {0}")]
    Schedule(#[from] ScheduleError),
    #[error("비밀번호를 해시할 수 없다: {0}")]
    PasswordHash(String),
    #[error("DB 오류: {0}")]
    Db(#[from] sqlx::Error),
}

/// 가상 데이터를 넣는다. DB가 비어 있지 않으면 `reset`일 때만 지우고 다시 넣는다.
pub async fn seed(
    pool: &MySqlPool,
    cfg: &SeedConfig,
    reset: bool,
) -> Result<SeedSummary, SeedError> {
    cfg.validate()?;

    if reset {
        // 단지가 없어도 다른 테이블에 행이 남아 있을 수 있으므로 항상 모두 비운다.
        truncate_all(pool).await?;
    } else {
        let existing = sqlx::query_scalar!("SELECT COUNT(*) AS `n!: i64` FROM complexes")
            .fetch_one(pool)
            .await?;
        if existing > 0 {
            return Err(SeedError::NotEmpty);
        }
    }

    let data = generate(cfg)?;
    // 해시는 한 번만 계산해 모든 가상 사용자에게 쓴다(수천 번 해시하면 몇 분이 걸린다).
    let password_hash = hash_password(cfg)?;

    let mut tx = pool.begin().await?;
    insert_all(&mut tx, cfg, &data, &password_hash).await?;
    tx.commit().await?;

    Ok(SeedSummary {
        complexes: data.complexes.len() as u64,
        users: data.users.len() as u64,
        classes: data.classes.len() as u64,
        class_slots: data.class_slots.len() as u64,
        rounds: data.rounds.len() as u64,
        seats: data.classes.len() as u64 * u64::from(cfg.class_capacity),
        notices: data.notices.len() as u64,
    })
}

fn hash_password(cfg: &SeedConfig) -> Result<String, SeedError> {
    // 테스트 데이터이므로 소금값도 설정의 seed에서 결정적으로 만든다.
    let mut salt_bytes = [0u8; 16];
    salt_bytes[..8].copy_from_slice(&cfg.seed.to_le_bytes());
    salt_bytes[8..].copy_from_slice(&cfg.seed.to_be_bytes());
    let salt =
        SaltString::encode_b64(&salt_bytes).map_err(|e| SeedError::PasswordHash(e.to_string()))?;
    Argon2::default()
        .hash_password(cfg.password.as_bytes(), &salt)
        .map(|hash| hash.to_string())
        .map_err(|e| SeedError::PasswordHash(e.to_string()))
}

async fn truncate_all(pool: &MySqlPool) -> Result<(), sqlx::Error> {
    // 외래 키 검사 설정은 연결 단위이므로 한 연결에서 처리한다.
    let mut conn = pool.acquire().await?;
    sqlx::query("SET FOREIGN_KEY_CHECKS = 0")
        .execute(&mut *conn)
        .await?;
    let mut result = Ok(());
    for table in ALL_TABLES {
        if let Err(err) = sqlx::query(&format!("TRUNCATE TABLE {table}"))
            .execute(&mut *conn)
            .await
        {
            result = Err(err);
            break;
        }
    }
    sqlx::query("SET FOREIGN_KEY_CHECKS = 1")
        .execute(&mut *conn)
        .await?;
    result
}

async fn insert_all(
    tx: &mut Transaction<'_, MySql>,
    cfg: &SeedConfig,
    data: &Generated,
    password_hash: &str,
) -> Result<(), sqlx::Error> {
    for chunk in data.complexes.chunks(CHUNK_ROWS) {
        let mut qb = QueryBuilder::<MySql>::new("INSERT INTO complexes (id, name) ");
        qb.push_values(chunk, |mut b, row| {
            b.push_bind(row.id).push_bind(&row.name);
        });
        qb.build().execute(&mut **tx).await?;
    }

    for chunk in data.users.chunks(CHUNK_ROWS) {
        let mut qb = QueryBuilder::<MySql>::new(
            "INSERT INTO users (id, complex_id, login, password_hash, dong, ho, name, is_admin) ",
        );
        qb.push_values(chunk, |mut b, row| {
            b.push_bind(row.id)
                .push_bind(row.complex_id)
                .push_bind(&row.login)
                .push_bind(password_hash)
                .push_bind(&row.dong)
                .push_bind(&row.ho)
                .push_bind(&row.name)
                .push_bind(row.is_admin);
        });
        qb.build().execute(&mut **tx).await?;
    }

    for chunk in data.notices.chunks(CHUNK_ROWS) {
        let mut qb =
            QueryBuilder::<MySql>::new("INSERT INTO notices (id, complex_id, title, body) ");
        qb.push_values(chunk, |mut b, row| {
            b.push_bind(row.id)
                .push_bind(row.complex_id)
                .push_bind(&row.name)
                .push_bind("가상 공지 본문입니다.");
        });
        qb.build().execute(&mut **tx).await?;
    }

    for (table, rows) in [
        ("courses", &data.courses),
        ("instructors", &data.instructors),
    ] {
        for chunk in rows.chunks(CHUNK_ROWS) {
            let mut qb =
                QueryBuilder::<MySql>::new(format!("INSERT INTO {table} (id, complex_id, name) "));
            qb.push_values(chunk, |mut b, row| {
                b.push_bind(row.id)
                    .push_bind(row.complex_id)
                    .push_bind(&row.name);
            });
            qb.build().execute(&mut **tx).await?;
        }
    }

    for chunk in data.rounds.chunks(CHUNK_ROWS) {
        let mut qb = QueryBuilder::<MySql>::new(
            "INSERT INTO rounds (id, complex_id, target_month, open_at, close_at, max_per_user) ",
        );
        qb.push_values(chunk, |mut b, row| {
            b.push_bind(row.id)
                .push_bind(row.complex_id)
                .push_bind(&cfg.target_month)
                .push_bind(cfg.open_at.naive_utc())
                .push_bind(cfg.close_at.naive_utc())
                .push_bind(cfg.max_per_user);
        });
        qb.build().execute(&mut **tx).await?;
    }

    for chunk in data.classes.chunks(CHUNK_ROWS) {
        let mut qb = QueryBuilder::<MySql>::new(
            "INSERT INTO classes (id, complex_id, round_id, course_id, instructor_id, days_mask, start_block, block_count, capacity) ",
        );
        qb.push_values(chunk, |mut b, row| {
            b.push_bind(row.id)
                .push_bind(row.complex_id)
                .push_bind(row.round_id)
                .push_bind(row.course_id)
                .push_bind(row.instructor_id)
                .push_bind(row.schedule.days_mask)
                .push_bind(row.schedule.start_block)
                .push_bind(row.schedule.block_count)
                .push_bind(cfg.class_capacity);
        });
        qb.build().execute(&mut **tx).await?;
    }

    for chunk in data.class_slots.chunks(CHUNK_ROWS) {
        let mut qb =
            QueryBuilder::<MySql>::new("INSERT INTO class_slots (class_id, slot_id, complex_id) ");
        qb.push_values(chunk, |mut b, row| {
            b.push_bind(row.class_id)
                .push_bind(row.slot_id)
                .push_bind(row.complex_id);
        });
        qb.build().execute(&mut **tx).await?;
    }
    Ok(())
}
