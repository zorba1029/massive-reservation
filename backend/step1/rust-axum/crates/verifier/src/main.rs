//! 정합성 검증 도구 실행 파일.
//! 종료 코드: 위반 없음 0, 위반 있음 2, 입력·DB 오류 1.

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
    /// 부하 발생기가 남긴 성공 응답 파일(JSONL)
    #[arg(long)]
    successes: Option<PathBuf>,
    /// 결과를 JSON으로 쓸 경로
    #[arg(long)]
    out: Option<PathBuf>,
}

#[tokio::main]
async fn main() -> ExitCode {
    let args = Args::parse();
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
    let report = run_checks(&pool, args.successes.as_deref())
        .await
        .map_err(|e| e.to_string())?;
    let json = serde_json::to_string(&report).map_err(|e| e.to_string())?;
    println!("{json}");
    if let Some(path) = &args.out {
        std::fs::write(path, &json).map_err(|e| format!("{}에 쓸 수 없다: {e}", path.display()))?;
    }
    Ok(report)
}
