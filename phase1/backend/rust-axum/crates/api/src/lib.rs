//! phase 1 예약 API.

pub mod auth;
mod config;
mod db;
pub mod error;
mod handlers;
pub mod judge;
mod metrics;
mod routes;

use std::sync::Arc;

use sqlx::MySqlPool;
use tokio::sync::Semaphore;

pub use auth::{AuthUser, TokenKeys};
pub use config::{AppConfig, AvailabilityMode, ConfigError, JudgeMode};
pub use error::ApiError;
pub use metrics::Metrics;
pub use routes::build_router;

/// 모든 요청 처리기가 함께 쓰는 상태. 사용자별 상태는 두지 않는다.
#[derive(Clone)]
pub struct AppState {
    pub pool: MySqlPool,
    pub metrics: Arc<Metrics>,
    pub auth: Arc<TokenKeys>,
    pub config: Arc<AppConfig>,
    pub judge: judge::Judge,
    /// 동시에 도는 비밀번호 해시 계산 수의 상한.
    pub login_hash_limiter: Arc<Semaphore>,
}

/// 비밀번호 해시를 동시에 계산하는 수. CPU 코어 수만큼이다.
fn login_hash_concurrency() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2)
}

impl AppState {
    pub fn new(pool: MySqlPool, config: &AppConfig) -> Result<Self, prometheus::Error> {
        let metrics = Arc::new(Metrics::new()?);
        metrics.set_config_info(config);
        let judge = judge::Judge::new(pool.clone(), config.judge_max_retries)
            .with_mode(config.judge_mode)
            .with_upstream(judge::Upstream {
                delay: std::time::Duration::from_millis(config.upstream_delay_ms),
                in_tx: config.upstream_in_tx,
            })
            .with_metrics(metrics.clone());
        Ok(Self {
            pool,
            metrics,
            judge,
            login_hash_limiter: Arc::new(Semaphore::new(login_hash_concurrency())),
            auth: Arc::new(TokenKeys::new(&config.jwt_secret, config.token_ttl_sec)),
            config: Arc::new(config.clone()),
        })
    }
}
