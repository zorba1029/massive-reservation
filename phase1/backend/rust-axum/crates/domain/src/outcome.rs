//! 예약·취소 판정의 결과.

use serde::{Deserialize, Serialize};

/// 판정 결과. 문자열 표현은 API 응답의 `code`와 지표의 라벨로 그대로 쓴다.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Outcome {
    /// 예약 확정.
    Confirmed,
    /// 취소 완료.
    Cancelled,
    /// 정원이 찼다.
    SoldOut,
    /// 이미 이 반을 예약했다.
    Duplicate,
    /// 1인당 상한을 넘는다.
    LimitExceeded,
    /// 이미 예약한 반과 시간이 겹친다.
    TimeConflict,
    /// 아직 오픈 전이다.
    NotOpen,
    /// 마감됐다.
    Closed,
}

impl Outcome {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Confirmed => "CONFIRMED",
            Self::Cancelled => "CANCELLED",
            Self::SoldOut => "SOLD_OUT",
            Self::Duplicate => "DUPLICATE",
            Self::LimitExceeded => "LIMIT_EXCEEDED",
            Self::TimeConflict => "TIME_CONFLICT",
            Self::NotOpen => "NOT_OPEN",
            Self::Closed => "CLOSED",
        }
    }

    /// 사용자에게 보여 줄 설명.
    pub fn message(&self) -> &'static str {
        match self {
            Self::Confirmed => "예약되었습니다.",
            Self::Cancelled => "취소되었습니다.",
            Self::SoldOut => "마감되었습니다.",
            Self::Duplicate => "이미 예약한 강좌입니다.",
            Self::LimitExceeded => "예약할 수 있는 강좌 수를 넘었습니다.",
            Self::TimeConflict => "이미 예약한 강좌와 시간이 겹칩니다.",
            Self::NotOpen => "아직 예약 오픈 전입니다.",
            Self::Closed => "예약이 마감되었습니다.",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Outcome; 8] = [
        Outcome::Confirmed,
        Outcome::Cancelled,
        Outcome::SoldOut,
        Outcome::Duplicate,
        Outcome::LimitExceeded,
        Outcome::TimeConflict,
        Outcome::NotOpen,
        Outcome::Closed,
    ];

    #[test]
    fn serialized_form_matches_as_str() {
        for outcome in ALL {
            let json = serde_json::to_string(&outcome).unwrap();
            assert_eq!(json, format!("\"{}\"", outcome.as_str()));
        }
    }

    #[test]
    fn every_outcome_has_a_message() {
        for outcome in ALL {
            assert!(!outcome.message().is_empty());
        }
    }
}
