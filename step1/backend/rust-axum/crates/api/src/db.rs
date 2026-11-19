//! DB 연결 얻기. 조회·평소 기능·관리 기능·로그인이 함께 쓴다.
//!
//! 요청 하나가 연결 하나를 얻어 그 요청의 쿼리를 모두 실행한다. 연결을 얻으며 기다린 시간을
//! 지표로 남겨, 예약 폭주 때 연결 풀 앞에서 누가 얼마나 기다렸는지 볼 수 있게 한다.
//! 판정(`judge`)은 트랜잭션을 시작할 때 따로 기록한다.

use std::time::Instant;

use sqlx::MySql;
use sqlx::pool::PoolConnection;

use crate::AppState;
use crate::error::ApiError;

/// 지표의 `pool` 라벨. 지금은 풀이 하나뿐이다(풀 분리는 구성 L3).
pub const DEFAULT_POOL: &str = "default";

/// 연결을 얻고, 기다린 시간을 `db_pool_acquire_duration_seconds`에 기록한다.
/// 얻지 못하면(대기 시간 초과, DB 접속 불가) 판정과 마찬가지로 `BUSY`로 답한다.
pub async fn acquire(state: &AppState) -> Result<PoolConnection<MySql>, ApiError> {
    let started = Instant::now();
    let acquired = state.pool.acquire().await;
    state
        .metrics
        .observe_pool_acquire(DEFAULT_POOL, started.elapsed());
    acquired.map_err(|err| {
        eprintln!("DB 연결을 얻지 못했다: {err}");
        ApiError::Busy
    })
}
