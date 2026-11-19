//! phase 1 예약 API 실행 파일.

use std::process::ExitCode;
use std::time::Duration;

use api::{AppConfig, AppState, build_router};
use sqlx::mysql::MySqlPoolOptions;
use tokio::net::TcpListener;

/// DB 연결을 얻기까지 기다리는 최대 시간.
const DB_ACQUIRE_TIMEOUT: Duration = Duration::from_secs(3);

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), String> {
    let config = AppConfig::from_env().map_err(|e| e.to_string())?;
    // 서버는 DB가 아직 준비되지 않았어도 뜬다. 상태는 /healthz가 알려 준다.
    let lock_wait_timeout_sec = config.db_lock_wait_timeout_sec;
    let pool = MySqlPoolOptions::new()
        .max_connections(config.db_max_connections)
        .acquire_timeout(DB_ACQUIRE_TIMEOUT)
        // 행 잠금을 오래 기다리지 않게 한다. 넘으면 판정이 재시도하거나 BUSY로 끝난다.
        .after_connect(move |conn, _meta| {
            Box::pin(async move {
                sqlx::query(&format!(
                    "SET SESSION innodb_lock_wait_timeout = {lock_wait_timeout_sec}"
                ))
                .execute(conn)
                .await
                .map(|_| ())
            })
        })
        .connect_lazy(&config.database_url)
        .map_err(|e| format!("DB 설정이 잘못됐다: {e}"))?;
    let state = AppState::new(pool, &config).map_err(|e| format!("지표를 등록할 수 없다: {e}"))?;
    let listener = TcpListener::bind(config.addr)
        .await
        .map_err(|e| format!("{}에 열 수 없다: {e}", config.addr))?;
    eprintln!("listening on {}", config.addr);
    axum::serve(listener, build_router(state))
        .with_graceful_shutdown(shutdown_signal())
        .await
        .map_err(|e| format!("서버 오류: {e}"))
}

/// SIGINT 또는 SIGTERM을 받으면 진행 중인 요청을 끝내고 종료한다.
async fn shutdown_signal() {
    let interrupt = tokio::signal::ctrl_c();
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        match signal(SignalKind::terminate()) {
            Ok(mut terminate) => {
                tokio::select! {
                    _ = interrupt => {}
                    _ = terminate.recv() => {}
                }
            }
            Err(_) => {
                let _ = interrupt.await;
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = interrupt.await;
    }
}
