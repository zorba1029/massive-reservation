//! DB 오류를 판정에 필요한 종류로 나눈다.

use sqlx::mysql::MySqlDatabaseError;

/// MySQL 오류 번호.
const ER_DUP_ENTRY: u16 = 1062;
const ER_CHECK_CONSTRAINT_VIOLATED: u16 = 3819;
const ER_LOCK_DEADLOCK: u16 = 1213;
const ER_LOCK_WAIT_TIMEOUT: u16 = 1205;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DbFailure {
    /// 유일 제약 위반. `index`는 인덱스 이름이다(기본 키는 `PRIMARY`).
    Duplicate {
        index: String,
    },
    /// CHECK 제약 위반. `name`은 제약 이름이다.
    CheckViolated {
        name: String,
    },
    /// 교착. 트랜잭션은 이미 되돌려졌다.
    Deadlock,
    /// 잠금 대기 시간 초과.
    LockWaitTimeout,
    /// 연결을 얻지 못했거나 연결이 끊겼다.
    ConnectionLost,
    Other,
}

pub fn classify(err: &sqlx::Error) -> DbFailure {
    match err {
        sqlx::Error::Database(db) => match db.try_downcast_ref::<MySqlDatabaseError>() {
            Some(mysql) => match mysql.number() {
                ER_DUP_ENTRY => DbFailure::Duplicate {
                    index: duplicate_index(mysql.message()),
                },
                ER_CHECK_CONSTRAINT_VIOLATED => DbFailure::CheckViolated {
                    name: first_quoted(mysql.message()),
                },
                ER_LOCK_DEADLOCK => DbFailure::Deadlock,
                ER_LOCK_WAIT_TIMEOUT => DbFailure::LockWaitTimeout,
                _ => DbFailure::Other,
            },
            None => DbFailure::Other,
        },
        sqlx::Error::Io(_)
        | sqlx::Error::PoolTimedOut
        | sqlx::Error::PoolClosed
        | sqlx::Error::WorkerCrashed => DbFailure::ConnectionLost,
        _ => DbFailure::Other,
    }
}

/// `Duplicate entry '1-2' for key 'reservations.uq_reservations_class_user'`에서 인덱스 이름을 꺼낸다.
fn duplicate_index(message: &str) -> String {
    let quoted = last_quoted(message);
    match quoted.rsplit_once('.') {
        Some((_table, index)) => index.to_string(),
        None => quoted,
    }
}

/// `Check constraint 'ck_quota_within_max' is violated.`에서 제약 이름을 꺼낸다.
fn first_quoted(message: &str) -> String {
    message.split('\'').nth(1).unwrap_or_default().to_string()
}

fn last_quoted(message: &str) -> String {
    let parts: Vec<&str> = message.split('\'').collect();
    // 따옴표로 둘러싸인 조각은 홀수 번째에 있다. 마지막 것을 고른다.
    parts
        .iter()
        .rev()
        .skip(1)
        .step_by(2)
        .next()
        .copied()
        .unwrap_or_default()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_index_name_with_table_prefix() {
        let message = "Duplicate entry '1-2' for key 'reservations.uq_reservations_class_user'";
        assert_eq!(duplicate_index(message), "uq_reservations_class_user");
    }

    #[test]
    fn reads_primary_key_name() {
        assert_eq!(
            duplicate_index("Duplicate entry '1' for key 'complexes.PRIMARY'"),
            "PRIMARY"
        );
        assert_eq!(
            duplicate_index("Duplicate entry '1' for key 'PRIMARY'"),
            "PRIMARY"
        );
    }

    #[test]
    fn reads_entry_values_that_contain_dots() {
        assert_eq!(
            duplicate_index("Duplicate entry 'a.b' for key 'users.uq_users_login'"),
            "uq_users_login"
        );
    }

    #[test]
    fn reads_check_constraint_name() {
        assert_eq!(
            first_quoted("Check constraint 'ck_quota_within_max' is violated."),
            "ck_quota_within_max"
        );
    }
}
