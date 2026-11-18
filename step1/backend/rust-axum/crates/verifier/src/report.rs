//! 검증 결과와 오류 타입.

use std::path::PathBuf;

use serde::Serialize;
use thiserror::Error;

/// 불변 조건 위반 한 건.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Violation {
    /// 검사 이름. 예: `capacity_exceeded`
    pub check: &'static str,
    pub complex_id: u64,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Report {
    pub checked_at_ms: u64,
    /// 확정 상태인 예약 수.
    pub confirmed_total: u64,
    /// 번복된 예약 수.
    pub revoked_total: u64,
    /// 부하 발생기가 받은 성공 응답 수. 성공 응답 파일을 주지 않으면 `None`.
    pub client_successes: Option<u64>,
    pub violations: Vec<Violation>,
}

/// 검증을 수행하지 못한 경우. "위반 없음"과 구분하기 위해 오류로 돌려준다.
#[derive(Debug, Error)]
pub enum VerifyError {
    #[error("DB 오류: {0}")]
    Db(#[from] sqlx::Error),
    #[error("성공 응답 파일을 읽을 수 없다: {0}")]
    SuccessFileMissing(PathBuf),
    #[error("성공 응답 파일이 비어 있다: {0}")]
    SuccessFileEmpty(PathBuf),
    #[error("성공 응답 파일의 {line}번째 줄을 해석할 수 없다")]
    SuccessFileMalformed { line: usize },
}
