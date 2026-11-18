//! 환경 변수에서 읽는 실행 설정.

use std::net::SocketAddr;

use thiserror::Error;

const DEFAULT_ADDR: &str = "0.0.0.0:8080";
const DEFAULT_DB_MAX_CONNECTIONS: u32 = 50;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppConfig {
    pub addr: SocketAddr,
    pub database_url: String,
    pub db_max_connections: u32,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ConfigError {
    #[error("환경 변수 {0}이(가) 없다")]
    Missing(&'static str),
    #[error("환경 변수 {name}의 값이 잘못됐다: {value}")]
    Invalid { name: &'static str, value: String },
}

impl AppConfig {
    /// `API_ADDR`, `DATABASE_URL`, `DB_MAX_CONNECTIONS`를 읽는다.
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
        let db_max_connections = match lookup("DB_MAX_CONNECTIONS") {
            None => DEFAULT_DB_MAX_CONNECTIONS,
            Some(text) => match text.parse::<u32>() {
                Ok(n) if n > 0 => n,
                _ => {
                    return Err(ConfigError::Invalid {
                        name: "DB_MAX_CONNECTIONS",
                        value: text,
                    });
                }
            },
        };
        Ok(Self {
            addr,
            database_url,
            db_max_connections,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn defaults_apply_when_only_database_url_is_set() {
        let config = AppConfig::from_lookup(lookup(&[("DATABASE_URL", "mysql://x")])).unwrap();
        assert_eq!(config.addr.port(), 8080);
        assert_eq!(config.db_max_connections, 50);
    }

    #[test]
    fn missing_database_url_is_rejected() {
        assert_eq!(
            AppConfig::from_lookup(lookup(&[])),
            Err(ConfigError::Missing("DATABASE_URL"))
        );
    }

    #[test]
    fn zero_or_non_numeric_pool_size_is_rejected() {
        for bad in [
            &[("DATABASE_URL", "mysql://x"), ("DB_MAX_CONNECTIONS", "0")],
            &[
                ("DATABASE_URL", "mysql://x"),
                ("DB_MAX_CONNECTIONS", "many"),
            ],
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
        let result = AppConfig::from_lookup(lookup(&[
            ("DATABASE_URL", "mysql://x"),
            ("API_ADDR", "nowhere"),
        ]));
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
