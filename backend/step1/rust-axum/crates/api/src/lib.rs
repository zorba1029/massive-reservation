//! step 1 예약 API.

pub mod auth;
mod config;
pub mod error;
mod handlers;
pub mod judge;
mod metrics;
mod routes;

use std::sync::Arc;

use sqlx::MySqlPool;

pub use auth::{AuthUser, TokenKeys};
pub use config::{AppConfig, ConfigError};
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
}

impl AppState {
    pub fn new(pool: MySqlPool, config: &AppConfig) -> Result<Self, prometheus::Error> {
        let metrics = Arc::new(Metrics::new()?);
        let judge =
            judge::Judge::new(pool.clone(), config.judge_max_retries).with_metrics(metrics.clone());
        Ok(Self {
            pool,
            metrics,
            judge,
            auth: Arc::new(TokenKeys::new(&config.jwt_secret, config.token_ttl_sec)),
            config: Arc::new(config.clone()),
        })
    }
}
