//! 환경 변수에서 읽는 실행 설정.

use std::net::SocketAddr;

use thiserror::Error;

const DEFAULT_ADDR: &str = "0.0.0.0:8080";
const DEFAULT_DB_MAX_CONNECTIONS: u32 = 50;
/// 토큰 유효 시간 기본값(초). 오픈 직전에 로그인이 몰리지 않도록 넉넉하게 둔다.
const DEFAULT_TOKEN_TTL_SEC: u64 = 12 * 60 * 60;
const DEFAULT_CORS_ALLOWED_ORIGIN: &str = "http://localhost:3000";
/// 교착·잠금 대기 시간 초과가 났을 때 판정을 다시 시도하는 횟수의 기본값.
const DEFAULT_JUDGE_MAX_RETRIES: u32 = 2;
/// 행 잠금을 기다리는 최대 시간 기본값(초). MySQL 기본값 50초는 오픈 순간에는 너무 길다.
const DEFAULT_DB_LOCK_WAIT_TIMEOUT_SEC: u64 = 5;
/// DB 연결을 얻기까지 기다리는 최대 시간의 기본값(밀리초).
const DEFAULT_DB_ACQUIRE_TIMEOUT_MS: u64 = 3000;
/// 서명 키의 최소 길이(바이트).
const MIN_JWT_SECRET_BYTES: usize = 32;

/// 예약 판정의 방식.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JudgeMode {
    /// 권장 구조(L1): 짧은 트랜잭션 하나, 조건부 갱신으로 좌석을 판정한다.
    Atomic,
    /// 비교 대상: 확정 수를 세고 나서 넣는다.
    Legacy,
}

impl JudgeMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Atomic => "atomic",
            Self::Legacy => "legacy",
        }
    }
}

/// 잔여석 조회의 방식.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AvailabilityMode {
    /// 반의 확정 수 컬럼을 쿼리 한 번으로 읽는다.
    Counter,
    /// 비교 대상: 반마다 쿼리를 보내 확정 수를 센다.
    PerClass,
}

impl AvailabilityMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Counter => "counter",
            Self::PerClass => "per_class",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppConfig {
    pub addr: SocketAddr,
    pub database_url: String,
    pub db_max_connections: u32,
    /// 토큰 서명 키.
    pub jwt_secret: String,
    pub token_ttl_sec: u64,
    /// 브라우저에서 이 API를 직접 호출할 수 있는 화면의 주소.
    pub cors_allowed_origin: String,
    pub judge_max_retries: u32,
    /// 행 잠금을 기다리는 최대 시간(초). 넘으면 그 요청은 재시도하거나 `BUSY`로 끝난다.
    pub db_lock_wait_timeout_sec: u64,
    /// 예약 판정의 방식. 기본은 권장 구조(`atomic`)다.
    pub judge_mode: JudgeMode,
    /// 단지서버를 흉내 낸 지연(밀리초). 0이면 없다.
    pub upstream_delay_ms: u64,
    /// 지연을 트랜잭션 안에서(연결을 쥔 채) 기다릴지.
    pub upstream_in_tx: bool,
    /// 잔여석 조회의 방식.
    pub availability_mode: AvailabilityMode,
    /// DB 연결을 얻기까지 기다리는 최대 시간(밀리초).
    pub db_acquire_timeout_ms: u64,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ConfigError {
    #[error("환경 변수 {0}이(가) 없다")]
    Missing(&'static str),
    #[error("환경 변수 {name}의 값이 잘못됐다: {value}")]
    Invalid { name: &'static str, value: String },
    #[error("환경 변수 JWT_SECRET은 {MIN_JWT_SECRET_BYTES}바이트 이상이어야 한다")]
    WeakSecret,
}

impl AppConfig {
    /// 환경 변수에서 설정을 읽는다.
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_lookup(|name| std::env::var(name).ok())
    }

    /// 환경 변수 조회 방법을 받아 설정을 만든다(테스트에서 환경을 건드리지 않기 위함).
    pub fn from_lookup(
        lookup: impl Fn(&'static str) -> Option<String>,
    ) -> Result<Self, ConfigError> {
        let addr_text = lookup("API_ADDR").unwrap_or_else(|| DEFAULT_ADDR.to_string());
        let addr = addr_text.parse().map_err(|_| ConfigError::Invalid {
            name: "API_ADDR",
            value: addr_text.clone(),
        })?;
        let database_url = lookup("DATABASE_URL").ok_or(ConfigError::Missing("DATABASE_URL"))?;
        let db_max_connections = positive(
            &lookup,
            "DB_MAX_CONNECTIONS",
            u64::from(DEFAULT_DB_MAX_CONNECTIONS),
        )? as u32;
        let jwt_secret = lookup("JWT_SECRET").ok_or(ConfigError::Missing("JWT_SECRET"))?;
        if jwt_secret.len() < MIN_JWT_SECRET_BYTES {
            return Err(ConfigError::WeakSecret);
        }
        let token_ttl_sec = positive(&lookup, "TOKEN_TTL_SEC", DEFAULT_TOKEN_TTL_SEC)?;
        let cors_allowed_origin = lookup("CORS_ALLOWED_ORIGIN")
            .unwrap_or_else(|| DEFAULT_CORS_ALLOWED_ORIGIN.to_string());
        let judge_max_retries = match lookup("JUDGE_MAX_RETRIES") {
            None => DEFAULT_JUDGE_MAX_RETRIES,
            Some(text) => text.parse::<u32>().map_err(|_| ConfigError::Invalid {
                name: "JUDGE_MAX_RETRIES",
                value: text,
            })?,
        };
        let db_lock_wait_timeout_sec = positive(
            &lookup,
            "DB_LOCK_WAIT_TIMEOUT_SEC",
            DEFAULT_DB_LOCK_WAIT_TIMEOUT_SEC,
        )?;
        let judge_mode = choice(
            &lookup,
            "JUDGE",
            &[("atomic", JudgeMode::Atomic), ("legacy", JudgeMode::Legacy)],
            JudgeMode::Atomic,
        )?;
        let upstream_delay_ms = match lookup("UPSTREAM_DELAY_MS") {
            None => 0,
            Some(text) => text.parse::<u64>().map_err(|_| ConfigError::Invalid {
                name: "UPSTREAM_DELAY_MS",
                value: text,
            })?,
        };
        let upstream_in_tx = choice(
            &lookup,
            "UPSTREAM_IN_TX",
            &[("on", true), ("off", false)],
            false,
        )?;
        let availability_mode = choice(
            &lookup,
            "AVAILABILITY",
            &[
                ("counter", AvailabilityMode::Counter),
                ("per_class", AvailabilityMode::PerClass),
            ],
            AvailabilityMode::Counter,
        )?;
        let db_acquire_timeout_ms = positive(
            &lookup,
            "DB_ACQUIRE_TIMEOUT_MS",
            DEFAULT_DB_ACQUIRE_TIMEOUT_MS,
        )?;
        Ok(Self {
            addr,
            database_url,
            db_max_connections,
            jwt_secret,
            token_ttl_sec,
            cors_allowed_origin,
            judge_max_retries,
            db_lock_wait_timeout_sec,
            judge_mode,
            upstream_delay_ms,
            upstream_in_tx,
            availability_mode,
            db_acquire_timeout_ms,
        })
    }
}

/// 정해진 값 가운데 하나를 고르는 설정을 읽는다. 없으면 기본값이고, 모르는 값이면 오류다.
/// (모르는 값을 기본값으로 넘기면, 오타 하나로 다른 구성을 재게 된다.)
fn choice<T: Copy>(
    lookup: &impl Fn(&'static str) -> Option<String>,
    name: &'static str,
    options: &[(&str, T)],
    default: T,
) -> Result<T, ConfigError> {
    match lookup(name) {
        None => Ok(default),
        Some(text) => options
            .iter()
            .find(|(key, _)| *key == text)
            .map(|(_, value)| *value)
            .ok_or(ConfigError::Invalid { name, value: text }),
    }
}

/// 1 이상의 정수 설정을 읽는다. 없으면 기본값.
fn positive(
    lookup: &impl Fn(&'static str) -> Option<String>,
    name: &'static str,
    default: u64,
) -> Result<u64, ConfigError> {
    match lookup(name) {
        None => Ok(default),
        Some(text) => match text.parse::<u64>() {
            Ok(n) if n > 0 && n <= u64::from(u32::MAX) => Ok(n),
            _ => Err(ConfigError::Invalid { name, value: text }),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: (&str, &str) = ("JWT_SECRET", "0123456789abcdef0123456789abcdef");
    const DB: (&str, &str) = ("DATABASE_URL", "mysql://x");

    fn lookup(
        pairs: &'static [(&'static str, &'static str)],
    ) -> impl Fn(&'static str) -> Option<String> {
        move |name| {
            pairs
                .iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| v.to_string())
        }
    }

    #[test]
    fn defaults_apply_when_only_required_values_are_set() {
        let config = AppConfig::from_lookup(lookup(&[DB, SECRET])).unwrap();
        assert_eq!(config.addr.port(), 8080);
        assert_eq!(config.db_max_connections, 50);
        assert_eq!(config.token_ttl_sec, 43200);
        assert_eq!(config.cors_allowed_origin, "http://localhost:3000");
        assert_eq!(config.judge_max_retries, 2);
        assert_eq!(config.db_lock_wait_timeout_sec, 5);
    }

    #[test]
    fn defaults_are_l1() {
        let config = AppConfig::from_lookup(lookup(&[DB, SECRET])).unwrap();
        assert_eq!(config.judge_mode, JudgeMode::Atomic);
        assert_eq!(config.upstream_delay_ms, 0);
        assert!(!config.upstream_in_tx);
        assert_eq!(config.availability_mode, AvailabilityMode::Counter);
        assert_eq!(config.db_acquire_timeout_ms, 3000);
    }

    #[test]
    fn reads_l0_settings() {
        let config = AppConfig::from_lookup(lookup(&[
            DB,
            SECRET,
            ("JUDGE", "legacy"),
            ("UPSTREAM_DELAY_MS", "200"),
            ("UPSTREAM_IN_TX", "on"),
            ("AVAILABILITY", "per_class"),
            ("DB_ACQUIRE_TIMEOUT_MS", "30000"),
        ]))
        .unwrap();
        assert_eq!(config.judge_mode, JudgeMode::Legacy);
        assert_eq!(config.upstream_delay_ms, 200);
        assert!(config.upstream_in_tx);
        assert_eq!(config.availability_mode, AvailabilityMode::PerClass);
        assert_eq!(config.db_acquire_timeout_ms, 30000);
    }

    /// 오타 하나로 다른 구성을 재는 일이 없도록, 모르는 값은 기본값으로 넘어가지 않고 실패한다.
    #[test]
    fn rejects_unknown_values() {
        let cases: [(&'static str, &'static [(&'static str, &'static str)]); 5] = [
            ("JUDGE", &[DB, SECRET, ("JUDGE", "legcy")]),
            ("UPSTREAM_IN_TX", &[DB, SECRET, ("UPSTREAM_IN_TX", "yes")]),
            ("AVAILABILITY", &[DB, SECRET, ("AVAILABILITY", "bundle")]),
            (
                "UPSTREAM_DELAY_MS",
                &[DB, SECRET, ("UPSTREAM_DELAY_MS", "-1")],
            ),
            (
                "DB_ACQUIRE_TIMEOUT_MS",
                &[DB, SECRET, ("DB_ACQUIRE_TIMEOUT_MS", "0")],
            ),
        ];
        for (expected, pairs) in cases {
            let result = AppConfig::from_lookup(lookup(pairs));
            assert!(
                matches!(&result, Err(ConfigError::Invalid { name, .. }) if *name == expected),
                "{expected}: {result:?}"
            );
        }
    }

    #[test]
    fn missing_database_url_is_rejected() {
        assert_eq!(
            AppConfig::from_lookup(lookup(&[SECRET])),
            Err(ConfigError::Missing("DATABASE_URL"))
        );
    }

    #[test]
    fn missing_jwt_secret_is_rejected() {
        assert_eq!(
            AppConfig::from_lookup(lookup(&[DB])),
            Err(ConfigError::Missing("JWT_SECRET"))
        );
    }

    #[test]
    fn short_jwt_secret_is_rejected() {
        let result = AppConfig::from_lookup(lookup(&[
            DB,
            ("JWT_SECRET", "0123456789abcdef0123456789abcde"),
        ]));
        assert_eq!(result, Err(ConfigError::WeakSecret));
    }

    #[test]
    fn zero_or_non_numeric_pool_size_is_rejected() {
        for bad in [
            &[DB, SECRET, ("DB_MAX_CONNECTIONS", "0")],
            &[DB, SECRET, ("DB_MAX_CONNECTIONS", "many")],
        ] {
            let result = AppConfig::from_lookup(lookup(bad));
            assert!(
                matches!(
                    result,
                    Err(ConfigError::Invalid {
                        name: "DB_MAX_CONNECTIONS",
                        ..
                    })
                ),
                "{result:?}"
            );
        }
    }

    #[test]
    fn bad_address_is_rejected() {
        let result = AppConfig::from_lookup(lookup(&[DB, SECRET, ("API_ADDR", "nowhere")]));
        assert!(
            matches!(
                result,
                Err(ConfigError::Invalid {
                    name: "API_ADDR",
                    ..
                })
            ),
            "{result:?}"
        );
    }
}
