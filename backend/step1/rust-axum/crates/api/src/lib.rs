//! step 1 예약 API. Part A에서는 상태 확인, 서버 시각, 지표만 제공한다.

mod config;
mod metrics;
mod routes;

use std::sync::Arc;

use sqlx::MySqlPool;

pub use config::{AppConfig, ConfigError};
pub use metrics::Metrics;
pub use routes::build_router;

/// 모든 요청 처리기가 함께 쓰는 상태. 사용자별 상태는 두지 않는다.
#[derive(Clone)]
pub struct AppState {
    pub pool: MySqlPool,
    pub metrics: Arc<Metrics>,
}

impl AppState {
    pub fn new(pool: MySqlPool) -> Result<Self, prometheus::Error> {
        Ok(Self {
            pool,
            metrics: Arc::new(Metrics::new()?),
        })
    }
}
