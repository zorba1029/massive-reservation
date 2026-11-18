//! 예약·취소 판정. 요청 하나가 MySQL 트랜잭션 하나다.
//!
//! 잠금 순서는 모든 트랜잭션에서 같다:
//! `classes` → `reservations` → `user_round_quota` → `user_slots` → `reservation_events`.

mod cancel;
pub mod db_error;
mod reserve;

use std::sync::Arc;
use std::time::Duration;

use domain::Outcome;
use sqlx::MySqlPool;

use crate::metrics::Metrics;
use db_error::{DbFailure, classify};

/// 지표에 쓰는 연결 풀 이름.
const POOL_LABEL: &str = "default";
/// 재시도 사이에 쉬는 시간의 단위. 시도 횟수에 비례해 늘린다.
const RETRY_BACKOFF: Duration = Duration::from_millis(5);

/// 판정기. 연결 풀과 재시도 횟수를 가진다.
#[derive(Clone)]
pub struct Judge {
    pool: MySqlPool,
    /// 교착·잠금 대기 시간 초과가 났을 때 다시 시도하는 횟수.
    max_retries: u32,
    metrics: Option<Arc<Metrics>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReserveInput {
    pub complex_id: u64,
    pub user_id: u64,
    pub round_id: u64,
    pub class_id: u64,
    pub idem_key: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReserveResult {
    /// 확정. `replayed`는 같은 멱등 키의 이전 결과를 다시 돌려준 경우다.
    Confirmed { reservation_id: u64, replayed: bool },
    /// 업무상 거절. 아무것도 바뀌지 않았다.
    Rejected(Outcome),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CancelInput {
    pub complex_id: u64,
    pub user_id: u64,
    pub reservation_id: u64,
    pub idem_key: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CancelResult {
    /// 취소됨. `replayed`는 이미 취소된 예약이거나 같은 멱등 키의 재요청인 경우다.
    Cancelled { replayed: bool },
    /// 업무상 거절(마감). 아무것도 바뀌지 않았다.
    Rejected(Outcome),
}

#[derive(Debug)]
pub enum JudgeError {
    NotFound,
    Forbidden,
    /// 같은 멱등 키로 다른 반·다른 작업을 요청했다.
    IdempotencyKeyReused,
    /// 교착·잠금 대기·연결 부족으로 처리하지 못했다. 아무것도 바뀌지 않았다.
    Busy,
    /// 커밋 결과를 확인하지 못했다. 반영됐을 수도 있다.
    Unknown,
    Db(sqlx::Error),
}

/// 한 번의 시도가 끝나지 못한 이유.
enum Stop {
    /// 되돌려졌으므로 처음부터 다시 해도 된다.
    Retry,
    Fail(JudgeError),
}

impl Judge {
    pub fn new(pool: MySqlPool, max_retries: u32) -> Self {
        Self {
            pool,
            max_retries,
            metrics: None,
        }
    }

    /// 연결을 얻기까지 기다린 시간을 지표로 남긴다.
    pub fn with_metrics(mut self, metrics: Arc<Metrics>) -> Self {
        self.metrics = Some(metrics);
        self
    }

    /// 예약을 판정하고 기록한다.
    pub async fn reserve(&self, input: &ReserveInput) -> Result<ReserveResult, JudgeError> {
        let mut attempt = 0;
        loop {
            match reserve::attempt(self, input).await {
                Ok(result) => return Ok(result),
                Err(Stop::Fail(err)) => return Err(err),
                Err(Stop::Retry) if attempt < self.max_retries => {
                    attempt += 1;
                    tokio::time::sleep(RETRY_BACKOFF * attempt).await;
                }
                Err(Stop::Retry) => return Err(JudgeError::Busy),
            }
        }
    }

    /// 예약을 취소하고 좌석을 돌려준다.
    pub async fn cancel(&self, input: &CancelInput) -> Result<CancelResult, JudgeError> {
        let mut attempt = 0;
        loop {
            match cancel::attempt(self, input).await {
                Ok(result) => return Ok(result),
                Err(Stop::Fail(err)) => return Err(err),
                Err(Stop::Retry) if attempt < self.max_retries => {
                    attempt += 1;
                    tokio::time::sleep(RETRY_BACKOFF * attempt).await;
                }
                Err(Stop::Retry) => return Err(JudgeError::Busy),
            }
        }
    }

    /// 트랜잭션을 시작한다. 연결을 얻기까지 기다린 시간을 기록한다.
    async fn begin(&self) -> Result<sqlx::Transaction<'static, sqlx::MySql>, Stop> {
        let started = std::time::Instant::now();
        let tx = self.pool.begin().await;
        if let Some(metrics) = &self.metrics {
            metrics.observe_pool_acquire(POOL_LABEL, started.elapsed());
        }
        tx.map_err(before_commit)
    }
}

/// 커밋 이전 단계의 DB 오류. 아직 아무것도 반영되지 않았다.
fn before_commit(err: sqlx::Error) -> Stop {
    match classify(&err) {
        DbFailure::Deadlock | DbFailure::LockWaitTimeout => Stop::Retry,
        DbFailure::ConnectionLost => Stop::Fail(JudgeError::Busy),
        _ => Stop::Fail(JudgeError::Db(err)),
    }
}
