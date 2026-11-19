//! 응답 기록을 읽고 (사용자, 반)별 마지막 상태로 접는 규칙. DB가 필요 없다.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::Write;
use std::path::PathBuf;

use verifier::{ClientEvent, PairState, VerifyError, fold, read_events};

const U: u64 = 12;
const C: u64 = 3;

fn ev(evt: &str, code: &str, status: u16, seq: u64) -> ClientEvent {
    ClientEvent {
        evt: evt.parse().unwrap(),
        user_id: U,
        class_id: C,
        idem_key: format!("k{seq}"),
        code: code.to_string(),
        status,
        reservation_id: None,
        seq,
        t_ms: 0,
        dur_ms: 0,
    }
}

fn state(events: &[ClientEvent]) -> PairState {
    fold(events).pairs[&(U, C)]
}

fn file(lines: &[&str]) -> tempfile::NamedTempFile {
    let mut file = tempfile::NamedTempFile::new().unwrap();
    for line in lines {
        writeln!(file, "{line}").unwrap();
    }
    file.flush().unwrap();
    file
}

const LINE: &str = r#"{"evt":"reserve","user_id":12,"class_id":3,"idem_key":"k1","code":"CONFIRMED","status":201,"reservation_id":77,"seq":1,"t_ms":1794990000000,"dur_ms":12}"#;

#[test]
fn confirmed_is_confirmed_and_its_key_is_kept() {
    let view = fold(&[ev("reserve", "CONFIRMED", 201, 1)]);
    assert_eq!(view.pairs[&(U, C)], PairState::Confirmed);
    assert_eq!(view.confirmed_keys, vec![(U, C, "k1".to_string())]);
    assert!(view.users.contains(&U));
    assert_eq!(view.requests, 1);
    assert_eq!(view.by_code["CONFIRMED"], 1);
}

#[test]
fn confirmed_then_cancelled_is_not_confirmed() {
    let events = [
        ev("reserve", "CONFIRMED", 201, 1),
        ev("cancel", "CANCELLED", 200, 2),
    ];
    assert_eq!(state(&events), PairState::NotConfirmed);
    // 취소했어도 확정 이벤트는 이력에 남아야 하므로 키는 유지한다.
    assert_eq!(fold(&events).confirmed_keys.len(), 1);
}

#[test]
fn cancel_then_reserve_again_is_confirmed() {
    let events = [
        ev("reserve", "CONFIRMED", 201, 1),
        ev("cancel", "CANCELLED", 200, 2),
        ev("reserve", "CONFIRMED", 201, 3),
    ];
    assert_eq!(state(&events), PairState::Confirmed);
    assert_eq!(fold(&events).confirmed_keys.len(), 2);
}

#[test]
fn business_rejection_alone_is_not_confirmed() {
    for code in [
        "SOLD_OUT",
        "LIMIT_EXCEEDED",
        "TIME_CONFLICT",
        "NOT_OPEN",
        "CLOSED",
    ] {
        assert_eq!(
            state(&[ev("reserve", code, 409, 1)]),
            PairState::NotConfirmed,
            "{code}"
        );
    }
    assert_eq!(
        state(&[ev("reserve", "BUSY", 503, 1)]),
        PairState::NotConfirmed
    );
    assert_eq!(
        state(&[ev("reserve", "UNAUTHORIZED", 401, 1)]),
        PairState::NotConfirmed
    );
}

#[test]
fn timeout_makes_the_pair_uncertain() {
    assert_eq!(
        state(&[ev("reserve", "TIMEOUT", 0, 1)]),
        PairState::Uncertain
    );
    assert_eq!(
        state(&[ev("reserve", "NETWORK", 0, 1)]),
        PairState::Uncertain
    );
    assert_eq!(
        state(&[ev("reserve", "UNKNOWN", 503, 1)]),
        PairState::Uncertain
    );
    assert_eq!(
        state(&[ev("reserve", "INTERNAL", 500, 1)]),
        PairState::Uncertain
    );
}

#[test]
fn duplicate_after_timeout_resolves_to_confirmed() {
    let events = [
        ev("reserve", "TIMEOUT", 0, 1),
        ev("reserve", "DUPLICATE", 409, 2),
    ];
    assert_eq!(state(&events), PairState::Confirmed);
}

#[test]
fn rejection_after_timeout_stays_uncertain() {
    let events = [
        ev("reserve", "TIMEOUT", 0, 1),
        ev("reserve", "SOLD_OUT", 409, 2),
    ];
    assert_eq!(state(&events), PairState::Uncertain);
}

#[test]
fn rejections_do_not_change_a_confirmed_pair() {
    let events = [
        ev("reserve", "CONFIRMED", 201, 1),
        ev("reserve", "DUPLICATE", 409, 2),
        ev("reserve", "SOLD_OUT", 409, 3),
        ev("reserve", "TIMEOUT", 0, 4),
    ];
    // 이미 확정된 예약은 다시 보낸 예약 요청이 실패하거나 응답이 없어도 그대로다.
    assert_eq!(state(&events), PairState::Confirmed);
}

#[test]
fn cancel_without_answer_makes_a_confirmed_pair_uncertain() {
    let events = [
        ev("reserve", "CONFIRMED", 201, 1),
        ev("cancel", "TIMEOUT", 0, 2),
    ];
    assert_eq!(state(&events), PairState::Uncertain);
}

#[test]
fn events_are_folded_by_seq_not_file_order() {
    let events = [
        ev("reserve", "CONFIRMED", 201, 3),
        ev("cancel", "CANCELLED", 200, 2),
        ev("reserve", "CONFIRMED", 201, 1),
    ];
    assert_eq!(state(&events), PairState::Confirmed);
}

#[test]
fn replayed_confirmation_keeps_one_key() {
    let mut second = ev("reserve", "CONFIRMED", 200, 2);
    second.idem_key = "k1".to_string();
    let view = fold(&[ev("reserve", "CONFIRMED", 201, 1), second]);
    assert_eq!(view.confirmed_keys.len(), 1);
    assert_eq!(view.requests, 2);
}

#[test]
fn reads_event_lines_and_ignores_other_lines() {
    let f = file(&["", "k6가 남긴 다른 출력", LINE, "{\"other\":1}"]);
    let events = read_events(f.path()).unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].user_id, 12);
    assert_eq!(events[0].reservation_id, Some(77));
}

#[test]
fn missing_empty_and_malformed_files_are_errors() {
    let path = PathBuf::from("/nonexistent/events.jsonl");
    assert!(matches!(
        read_events(&path).unwrap_err(),
        VerifyError::EventsFileMissing(p) if p == path
    ));

    let empty = file(&["기록이 아닌 줄"]);
    assert!(matches!(
        read_events(empty.path()).unwrap_err(),
        VerifyError::EventsFileEmpty(_)
    ));

    let broken = file(&[LINE, r#"{"evt":"reserve","user_id":"#]);
    assert!(matches!(
        read_events(broken.path()).unwrap_err(),
        VerifyError::EventsFileMalformed { line: 2 }
    ));

    let unknown_kind = file(&[
        r#"{"evt":"refund","user_id":1,"class_id":1,"idem_key":"k","code":"X","status":200,"seq":1,"t_ms":0,"dur_ms":0}"#,
    ]);
    assert!(matches!(
        read_events(unknown_kind.path()).unwrap_err(),
        VerifyError::EventsFileMalformed { line: 1 }
    ));
}
