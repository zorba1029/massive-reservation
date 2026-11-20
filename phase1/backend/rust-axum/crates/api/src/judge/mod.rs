//! 예약·취소 판정. 요청 하나가 MySQL 트랜잭션 하나다.
//!
//! 예약 판정은 두 방식이 있다(`JUDGE` 설정).
//! - `atomic`(권장 구조, L1): 조건부 갱신의 영향 행 수로 좌석을 판정한다. 잠금 순서는 모든 트랜잭션에서 같다:
//!   `classes` → `reservations` → `user_round_quota` → `user_slots` → `reservation_events`.
//! - `legacy`(비교 대상 [가정]): 확정 수를 잠금 읽기로 세고 나서 넣는다. 위의 잠금 순서를 따르지 않는다.
//!
//! 취소는 방식과 무관하게 하나다.

mod cancel;
pub mod db_error;
mod legacy;
mod reserve;

use std::sync::Arc;
use std::time::Duration;

use domain::Outcome;
use sqlx::MySqlPool;

use crate::config::JudgeMode;
use crate::metrics::Metrics;
use db_error::{DbFailure, classify};

/// 지표에 쓰는 연결 풀 이름.
const POOL_LABEL: &str = "default";
/// 재시도 사이에 쉬는 시간의 단위. 시도 횟수에 비례해 늘린다.
const RETRY_BACKOFF: Duration = Duration::from_millis(5);
/// 지표에 쓰는 작업 이름.
const OP_RESERVE: &str = "reserve";
const OP_CANCEL: &str = "cancel";

/// 판정기. 연결 풀과 재시도 횟수를 가진다.
#[derive(Clone)]
pub struct Judge {
    pool: MySqlPool,
    /// 교착·잠금 대기 시간 초과가 났을 때 다시 시도하는 횟수.
    max_retries: u32,
    mode: JudgeMode,
    upstream: Upstream,
    metrics: Option<Arc<Metrics>>,
}

/// 단지서버를 흉내 낸 외부 호출 **[가정]**. 비교 대상으로 일부러 넣은 지연이다.
///
/// 새로 확정한 예약에만 `delay`만큼 기다린다. 거절과 재응답(같은 멱등 키)에는 지연이 없다.
/// - `in_tx = true`: 기록을 모두 쓴 뒤 **커밋 직전에** 기다린다. 그동안 연결과 행 잠금을 쥔다.
///   권장 구조(L1)의 규칙("트랜잭션 안에서 외부 호출을 하지 않는다")에 어긋나는 실험용 예외다.
/// - `in_tx = false`: **커밋 뒤에** 기다린다. 연결은 이미 돌려줬고, 응답만 늦어진다.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Upstream {
    pub delay: Duration,
    pub in_tx: bool,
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
    Retry(RetryReason),
    Fail(JudgeError),
}

/// 다시 시도하는 이유. 지표의 `reason` 값이다.
#[derive(Debug, Clone, Copy)]
enum RetryReason {
    Deadlock,
    LockWait,
    /// 같은 멱등 키의 요청이 동시에 기록됐다.
    Idem,
}

impl RetryReason {
    fn as_str(self) -> &'static str {
        match self {
            Self::Deadlock => "deadlock",
            Self::LockWait => "lock_wait",
            Self::Idem => "idem",
        }
    }
}

/// 판정 트랜잭션이 연결을 쥔 시간을 잰다. 시도 함수가 끝날 때(커밋·롤백 뒤) 지표에 남긴다.
struct TxTimer {
    op: &'static str,
    started: std::time::Instant,
    metrics: Option<Arc<Metrics>>,
}

impl Drop for TxTimer {
    fn drop(&mut self) {
        if let Some(metrics) = &self.metrics {
            metrics.observe_judge_tx(self.op, self.started.elapsed());
        }
    }
}

impl Judge {
    pub fn new(pool: MySqlPool, max_retries: u32) -> Self {
        Self {
            pool,
            max_retries,
            mode: JudgeMode::Atomic,
            upstream: Upstream::default(),
            metrics: None,
        }
    }

    /// 예약 판정 방식을 정한다. 기본은 `Atomic`이다.
    pub fn with_mode(mut self, mode: JudgeMode) -> Self {
        self.mode = mode;
        self
    }

    /// 외부 호출 흉내를 정한다. 기본은 지연 없음이다.
    pub fn with_upstream(mut self, upstream: Upstream) -> Self {
        self.upstream = upstream;
        self
    }

    /// 연결을 얻기까지 기다린 시간을 지표로 남긴다.
    pub fn with_metrics(mut self, metrics: Arc<Metrics>) -> Self {
        self.metrics = Some(metrics);
        self
    }

    /// 예약을 판정하고 기록한다. 재시도와 `BUSY` 처리는 두 방식이 함께 쓴다.
    pub async fn reserve(&self, input: &ReserveInput) -> Result<ReserveResult, JudgeError> {
        let mut attempt = 0;
        loop {
            let result = match self.mode {
                JudgeMode::Atomic => reserve::attempt(self, input).await,
                JudgeMode::Legacy => legacy::attempt(self, input).await,
            };
            match result {
                Ok(result) => {
                    // 커밋 뒤의 외부 호출: 새로 확정한 경우에만 기다린다.
                    if !self.upstream.in_tx
                        && matches!(
                            result,
                            ReserveResult::Confirmed {
                                replayed: false,
                                ..
                            }
                        )
                    {
                        self.wait_upstream().await;
                    }
                    return Ok(result);
                }
                Err(Stop::Fail(err)) => return Err(err),
                Err(Stop::Retry(reason)) => {
                    self.count_retry(OP_RESERVE, reason);
                    if attempt >= self.max_retries {
                        return Err(JudgeError::Busy);
                    }
                    attempt += 1;
                    tokio::time::sleep(RETRY_BACKOFF * attempt).await;
                }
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
                Err(Stop::Retry(reason)) => {
                    self.count_retry(OP_CANCEL, reason);
                    if attempt >= self.max_retries {
                        return Err(JudgeError::Busy);
                    }
                    attempt += 1;
                    tokio::time::sleep(RETRY_BACKOFF * attempt).await;
                }
            }
        }
    }

    /// 커밋 직전의 외부 호출(`in_tx`가 켜진 경우). 기록을 모두 쓴 뒤 시도 함수가 부른다.
    async fn upstream_before_commit(&self) {
        if self.upstream.in_tx {
            self.wait_upstream().await;
        }
    }

    async fn wait_upstream(&self) {
        if !self.upstream.delay.is_zero() {
            tokio::time::sleep(self.upstream.delay).await;
        }
    }

    /// 판정을 다시 시도하게 된 횟수. 재시도 한도를 넘겨 `BUSY`로 끝난 시도도 센다.
    fn count_retry(&self, op: &str, reason: RetryReason) {
        if let Some(metrics) = &self.metrics {
            metrics.count_judge_retry(op, reason.as_str());
        }
    }

    /// 트랜잭션이 연결을 쥔 시간을 재기 시작한다. 돌려받은 값이 사라질 때 기록된다.
    fn tx_timer(&self, op: &'static str) -> TxTimer {
        TxTimer {
            op,
            started: std::time::Instant::now(),
            metrics: self.metrics.clone(),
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
        DbFailure::Deadlock => Stop::Retry(RetryReason::Deadlock),
        DbFailure::LockWaitTimeout => Stop::Retry(RetryReason::LockWait),
        DbFailure::ConnectionLost => Stop::Fail(JudgeError::Busy),
        _ => Stop::Fail(JudgeError::Db(err)),
    }
}
