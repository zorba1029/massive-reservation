//! 검증 결과와 오류 타입.

use std::collections::BTreeMap;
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

/// 부하 발생기의 응답 기록 요약.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ClientSummary {
    /// 기록된 응답 수(예약과 취소).
    pub requests: u64,
    /// 기록에 등장한 사용자 수.
    pub users: u64,
    /// 마지막에 확정 예약을 하나 이상 가진 사용자 수.
    pub users_confirmed: u64,
    /// 응답 종류별 건수.
    pub by_code: BTreeMap<String, u64>,
    /// 결과를 모르는 (사용자, 반)의 수. 위반으로도 정상으로도 세지 않는다.
    pub uncertain_pairs: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Report {
    pub checked_at_ms: u64,
    /// 확정 상태인 예약 수.
    pub confirmed_total: u64,
    /// 번복된 예약 수.
    pub revoked_total: u64,
    /// 응답 기록 요약. 기록 파일을 주지 않으면 `None`.
    pub client: Option<ClientSummary>,
    pub violations: Vec<Violation>,
}

/// 검증을 수행하지 못한 경우. "위반 없음"과 구분하기 위해 오류로 돌려준다.
#[derive(Debug, Error)]
pub enum VerifyError {
    #[error("DB 오류: {0}")]
    Db(#[from] sqlx::Error),
    #[error("응답 기록 파일을 읽을 수 없다: {0}")]
    EventsFileMissing(PathBuf),
    #[error("응답 기록 파일에 기록이 한 건도 없다: {0}")]
    EventsFileEmpty(PathBuf),
    #[error("응답 기록 파일의 {line}번째 줄을 해석할 수 없다")]
    EventsFileMalformed { line: usize },
}
