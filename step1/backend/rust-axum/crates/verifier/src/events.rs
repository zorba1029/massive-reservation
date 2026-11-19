//! 부하 발생기가 남긴 응답 기록을 읽고, (사용자, 반)별로 "클라이언트가 아는 마지막 상태"로 접는다.
//!
//! 기록 파일은 JSONL이고 한 줄이 응답 하나다. `{"evt"`로 시작하지 않는 줄은 부하 발생기의
//! 다른 출력으로 보고 건너뛴다. `{"evt"`로 시작하는데 해석할 수 없는 줄은 오류다
//! (기록이 깨졌는데 "위반 없음"으로 끝나면 안 된다).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::str::FromStr;

use serde::Deserialize;

use crate::report::VerifyError;

/// 기록 줄의 시작. 이 문자열로 시작하는 줄만 응답 기록이다.
const EVENT_PREFIX: &str = "{\"evt\"";

/// 요청의 종류.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EventKind {
    Reserve,
    Cancel,
}

impl FromStr for EventKind {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "reserve" => Ok(Self::Reserve),
            "cancel" => Ok(Self::Cancel),
            other => Err(format!("알 수 없는 요청 종류: {other}")),
        }
    }
}

/// 응답 하나의 기록.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ClientEvent {
    pub evt: EventKind,
    pub user_id: u64,
    pub class_id: u64,
    pub idem_key: String,
    /// 서버 응답의 `code`. 응답을 받지 못했으면 `TIMEOUT` 또는 `NETWORK`.
    pub code: String,
    /// HTTP 상태. 응답을 받지 못했으면 0.
    pub status: u16,
    #[serde(default)]
    pub reservation_id: Option<u64>,
    /// 사용자별로 1씩 증가하는 번호. 한 사용자의 요청은 이 순서대로 일어났다.
    pub seq: u64,
    pub t_ms: u64,
    pub dur_ms: u64,
}

/// 클라이언트가 아는 (사용자, 반)의 마지막 상태.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PairState {
    /// 확정을 응답받았고 그 뒤에 취소하지 않았다.
    Confirmed,
    /// 확정을 받은 적이 없거나 취소가 끝났다.
    NotConfirmed,
    /// 결과를 모르는 요청이 있어 어느 쪽인지 알 수 없다.
    Uncertain,
}

/// 응답 기록 전체를 접은 결과.
#[derive(Debug, Clone, Default)]
pub struct ClientView {
    pub pairs: HashMap<(u64, u64), PairState>,
    /// 확정을 응답받은 요청의 (사용자, 반, 멱등 키). 뒤에 취소했더라도 남긴다(이력에는 있어야 한다).
    pub confirmed_keys: Vec<(u64, u64, String)>,
    /// 기록에 등장한 사용자.
    pub users: HashSet<u64>,
    /// 응답 종류별 건수.
    pub by_code: BTreeMap<String, u64>,
    pub requests: u64,
}

/// 응답 하나가 뜻하는 것.
enum Meaning {
    Confirmed,
    Cancelled,
    /// 서버가 "이미 예약돼 있다"고 답했다.
    AlreadyHeld,
    /// 처리되지 않은 것이 확실하다(업무상 거절, `BUSY`, 그 밖의 4xx).
    Rejected,
    /// 처리됐는지 알 수 없다(시간 초과, 연결 끊김, `UNKNOWN`, 그 밖의 5xx).
    Unknown,
}

fn meaning(event: &ClientEvent) -> Meaning {
    match event.code.as_str() {
        "CONFIRMED" => Meaning::Confirmed,
        "CANCELLED" => Meaning::Cancelled,
        "DUPLICATE" => Meaning::AlreadyHeld,
        "BUSY" => Meaning::Rejected,
        "UNKNOWN" | "TIMEOUT" | "NETWORK" => Meaning::Unknown,
        _ if event.status == 0 || event.status >= 500 => Meaning::Unknown,
        _ => Meaning::Rejected,
    }
}

/// 기록 파일을 읽는다. 파일이 없거나, 기록이 한 건도 없거나, 깨진 기록이 있으면 오류다.
pub fn read_events(path: &Path) -> Result<Vec<ClientEvent>, VerifyError> {
    let text = std::fs::read_to_string(path)
        .map_err(|_| VerifyError::EventsFileMissing(path.to_path_buf()))?;
    let mut events = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if !line.starts_with(EVENT_PREFIX) {
            continue;
        }
        let event: ClientEvent = serde_json::from_str(line)
            .map_err(|_| VerifyError::EventsFileMalformed { line: index + 1 })?;
        events.push(event);
    }
    if events.is_empty() {
        return Err(VerifyError::EventsFileEmpty(path.to_path_buf()));
    }
    Ok(events)
}

/// (사용자, 반)별로 `seq` 순서대로 접는다. 파일 안의 줄 순서에는 기대지 않는다.
pub fn fold(events: &[ClientEvent]) -> ClientView {
    let mut ordered: Vec<&ClientEvent> = events.iter().collect();
    ordered.sort_by_key(|e| (e.user_id, e.seq));

    let mut view = ClientView::default();
    let mut keys = BTreeSet::new();
    for event in ordered {
        view.requests += 1;
        view.users.insert(event.user_id);
        *view.by_code.entry(event.code.clone()).or_insert(0) += 1;

        let pair = (event.user_id, event.class_id);
        let before = view
            .pairs
            .get(&pair)
            .copied()
            .unwrap_or(PairState::NotConfirmed);
        let after = match (meaning(event), event.evt) {
            (Meaning::Confirmed, _) => {
                keys.insert((event.user_id, event.class_id, event.idem_key.clone()));
                PairState::Confirmed
            }
            (Meaning::AlreadyHeld, _) => PairState::Confirmed,
            (Meaning::Cancelled, _) => PairState::NotConfirmed,
            (Meaning::Rejected, _) => before,
            // 결과를 모르는 예약 요청은 이미 확정된 예약을 없애지 못하고,
            // 결과를 모르는 취소 요청은 없는 예약을 만들지 못한다.
            (Meaning::Unknown, EventKind::Reserve) if before == PairState::Confirmed => before,
            (Meaning::Unknown, EventKind::Cancel) if before == PairState::NotConfirmed => before,
            (Meaning::Unknown, _) => PairState::Uncertain,
        };
        view.pairs.insert(pair, after);
    }
    view.confirmed_keys = keys.into_iter().collect();
    view
}
