//! 가상 데이터 생성기. 설정 파일 하나로 단지·입주민·강좌·반·회차를 만든다.

mod config;
mod generate;
mod insert;

pub use config::{ConfigError, SeedConfig};
pub use generate::{Generated, generate};
pub use insert::{SeedError, SeedSummary, seed};
