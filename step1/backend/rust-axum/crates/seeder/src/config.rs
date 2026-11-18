//! 가상 데이터 설정. 단지의 모양과 규모를 코드가 아닌 설정 파일로 정한다.

use std::path::Path;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeedConfig {
    /// 난수 초깃값. 같은 설정이면 같은 데이터가 나온다.
    pub seed: u64,
    pub complexes: u64,
    pub users_per_complex: u64,
    pub courses_per_complex: u64,
    pub classes_per_complex: u64,
    pub instructors_per_complex: u64,
    pub class_capacity: u32,
    pub max_per_user: u32,
    /// 예약 대상 월. 예: "2026-12"
    pub target_month: String,
    pub open_at: DateTime<Utc>,
    pub close_at: DateTime<Utc>,
    /// 모든 가상 사용자의 비밀번호.
    pub password: String,
    /// 단지당 공지 수(평소 서비스를 대신하는 기능용).
    #[serde(default = "default_notices_per_complex")]
    pub notices_per_complex: u64,
}

fn default_notices_per_complex() -> u64 {
    20
}

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("설정 파일을 읽을 수 없다: {0}")]
    Io(#[from] std::io::Error),
    #[error("설정 파일 형식이 잘못됐다: {0}")]
    Parse(#[from] toml::de::Error),
    #[error("설정값이 잘못됐다: {0}")]
    Invalid(String),
}

impl SeedConfig {
    /// 설정 파일을 읽고 검증한다.
    pub fn from_path(path: &Path) -> Result<Self, ConfigError> {
        let text = std::fs::read_to_string(path)?;
        let config: SeedConfig = toml::from_str(&text)?;
        config.validate()?;
        Ok(config)
    }

    /// DB에 쓰기 전에 잘못된 값을 거절한다.
    pub fn validate(&self) -> Result<(), ConfigError> {
        let positive = [
            ("complexes", self.complexes),
            ("users_per_complex", self.users_per_complex),
            ("courses_per_complex", self.courses_per_complex),
            ("classes_per_complex", self.classes_per_complex),
            ("instructors_per_complex", self.instructors_per_complex),
            ("class_capacity", u64::from(self.class_capacity)),
            ("max_per_user", u64::from(self.max_per_user)),
        ];
        for (name, value) in positive {
            if value == 0 {
                return Err(ConfigError::Invalid(format!(
                    "{name}은(는) 1 이상이어야 한다"
                )));
            }
        }
        if self.courses_per_complex > self.classes_per_complex {
            return Err(ConfigError::Invalid(format!(
                "강좌 수({})가 반 수({})보다 많다. 강좌마다 반이 하나 이상 있어야 한다",
                self.courses_per_complex, self.classes_per_complex
            )));
        }
        if self.close_at <= self.open_at {
            return Err(ConfigError::Invalid(
                "close_at은 open_at보다 뒤여야 한다".to_string(),
            ));
        }
        if !is_valid_month(&self.target_month) {
            return Err(ConfigError::Invalid(format!(
                "target_month는 YYYY-MM 형식이어야 한다: {}",
                self.target_month
            )));
        }
        if self.password.is_empty() {
            return Err(ConfigError::Invalid("password가 비어 있다".to_string()));
        }
        Ok(())
    }
}

fn is_valid_month(text: &str) -> bool {
    let Some((year, month)) = text.split_once('-') else {
        return false;
    };
    let all_digits = |part: &str| part.bytes().all(|b| b.is_ascii_digit());
    year.len() == 4
        && month.len() == 2
        && all_digits(year)
        && all_digits(month)
        && matches!(month.parse::<u8>(), Ok(1..=12))
}
