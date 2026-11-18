//! 정합성 검증 도구. 부하 테스트 뒤에 DB의 최종 상태가 불변 조건을 지켰는지 확인한다.

mod checks;
mod report;

pub use checks::run_checks;
pub use report::{Report, VerifyError, Violation};
