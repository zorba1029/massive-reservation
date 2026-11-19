//! 가상 데이터 생성기 실행 파일.

use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use seeder::{SeedConfig, SeedError, SeedSummary, seed};
use sqlx::mysql::MySqlPoolOptions;

#[derive(Debug, Parser)]
#[command(about = "설정 파일대로 가상 단지·입주민·강좌·반·회차를 만든다")]
struct Args {
    /// 설정 파일(TOML) 경로
    #[arg(long)]
    config: PathBuf,
    /// 기존 데이터를 모두 지우고 다시 만든다
    #[arg(long)]
    reset: bool,
}

#[tokio::main]
async fn main() -> ExitCode {
    let args = Args::parse();
    match run(&args).await {
        Ok((summary, users_per_complex)) => {
            match serde_json::to_string(&summary) {
                Ok(json) => println!("{json}"),
                Err(err) => {
                    eprintln!("요약을 출력할 수 없다: {err}");
                    return ExitCode::FAILURE;
                }
            }
            let seats_per_complex = summary.seats as f64 / summary.complexes as f64;
            let fail_ratio = (1.0 - seats_per_complex / users_per_complex as f64).max(0.0);
            eprintln!(
                "단지당 좌석 {seats_per_complex:.0}석, 계정 {users_per_complex}개 → 전원이 신청하면 최소 {:.0}%가 실패",
                fail_ratio * 100.0
            );
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("{err}");
            ExitCode::FAILURE
        }
    }
}

async fn run(args: &Args) -> Result<(SeedSummary, u64), SeedError> {
    let config = SeedConfig::from_path(&args.config)?;
    let database_url = std::env::var("DATABASE_URL").map_err(|_| {
        SeedError::Config(seeder::ConfigError::Invalid(
            "환경 변수 DATABASE_URL이 없다".to_string(),
        ))
    })?;
    let pool = MySqlPoolOptions::new()
        .max_connections(2)
        .connect(&database_url)
        .await?;
    let summary = seed(&pool, &config, args.reset).await?;
    Ok((summary, config.users_per_complex))
}
