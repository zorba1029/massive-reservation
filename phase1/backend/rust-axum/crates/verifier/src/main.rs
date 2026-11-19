//! 정합성 검증 도구 실행 파일.
//! 종료 코드: 위반 없음 0, 위반 있음 2, 입력·DB·사용법 오류 1.
//! (make를 거치면 실패한 명령의 종료 코드가 모두 2로 바뀐다. 구별이 필요하면 직접 실행한다.)

use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use sqlx::mysql::MySqlPoolOptions;
use verifier::{Report, run_checks};

const EXIT_VIOLATIONS: u8 = 2;
const EXIT_ERROR: u8 = 1;

#[derive(Debug, Parser)]
#[command(about = "DB의 최종 상태가 예약 불변 조건을 지켰는지 검사한다")]
struct Args {
    /// 부하 발생기가 남긴 응답 기록 파일(JSONL). 주면 응답과 DB를 양방향으로 대조한다
    #[arg(long)]
    events: Option<PathBuf>,
    /// 결과를 JSON으로 쓸 경로
    #[arg(long)]
    out: Option<PathBuf>,
}

#[tokio::main]
async fn main() -> ExitCode {
    // 사용법 오류를 clap의 기본 종료 코드(2) 대신 1로 맞춘다. 2는 "위반 있음"만 뜻한다.
    let args = match Args::try_parse() {
        Ok(args) => args,
        Err(err) => {
            let is_error = err.use_stderr();
            // 출력에 실패해도 종료 코드는 그대로 돌려준다.
            let _ = err.print();
            return if is_error {
                ExitCode::from(EXIT_ERROR)
            } else {
                ExitCode::SUCCESS
            };
        }
    };
    match run(&args).await {
        Ok(report) if report.violations.is_empty() => ExitCode::SUCCESS,
        Ok(_) => ExitCode::from(EXIT_VIOLATIONS),
        Err(message) => {
            eprintln!("{message}");
            ExitCode::from(EXIT_ERROR)
        }
    }
}

async fn run(args: &Args) -> Result<Report, String> {
    let database_url =
        std::env::var("DATABASE_URL").map_err(|_| "환경 변수 DATABASE_URL이 없다".to_string())?;
    let pool = MySqlPoolOptions::new()
        .max_connections(2)
        .connect(&database_url)
        .await
        .map_err(|e| e.to_string())?;
    let report = run_checks(&pool, args.events.as_deref())
        .await
        .map_err(|e| e.to_string())?;
    let json = serde_json::to_string(&report).map_err(|e| e.to_string())?;
    println!("{json}");
    if let Some(path) = &args.out {
        std::fs::write(path, &json).map_err(|e| format!("{}에 쓸 수 없다: {e}", path.display()))?;
    }
    Ok(report)
}
