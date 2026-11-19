//! 시간 칸: 요일 × 10분 블록. 반이 차지하는 시간을 칸의 집합으로 표현해 겹침을 판정한다.

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// 한 칸의 길이(분).
pub const BLOCK_MINUTES: u8 = 10;
/// 하루의 칸 수.
pub const BLOCKS_PER_DAY: u8 = 144;
/// 한 주의 요일 수. 월요일이 0이다.
const DAYS_PER_WEEK: u8 = 7;
/// 유효한 요일 비트(bit0 = 월 ... bit6 = 일).
const VALID_DAY_BITS: u8 = 0b0111_1111;

/// 한 주 안의 시간 칸 번호. `day * 144 + block`, 0..1007.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SlotId(pub u16);

/// 반의 수업 일정: 요일 집합과 하루 안의 연속된 칸.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Schedule {
    pub days_mask: u8,
    pub start_block: u8,
    pub block_count: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ScheduleError {
    #[error("수업 요일이 하나도 없다")]
    NoDays,
    #[error("요일 비트가 범위를 벗어났다(bit0 = 월 ... bit6 = 일)")]
    InvalidDayBits,
    #[error("수업 길이가 0이다")]
    ZeroLength,
    #[error("수업이 자정을 넘긴다")]
    PastMidnight,
}

impl Schedule {
    /// 값을 검증해 일정을 만든다.
    pub fn new(days_mask: u8, start_block: u8, block_count: u8) -> Result<Self, ScheduleError> {
        if days_mask & !VALID_DAY_BITS != 0 {
            return Err(ScheduleError::InvalidDayBits);
        }
        if days_mask == 0 {
            return Err(ScheduleError::NoDays);
        }
        if block_count == 0 {
            return Err(ScheduleError::ZeroLength);
        }
        if u16::from(start_block) + u16::from(block_count) > u16::from(BLOCKS_PER_DAY) {
            return Err(ScheduleError::PastMidnight);
        }
        Ok(Self {
            days_mask,
            start_block,
            block_count,
        })
    }

    /// 이 일정이 차지하는 시간 칸. 요일 순, 그 안에서는 칸 순으로 정렬되어 있다.
    pub fn slots(&self) -> Vec<SlotId> {
        (0..DAYS_PER_WEEK)
            .filter(|day| self.days_mask & (1 << day) != 0)
            .flat_map(|day| {
                let first =
                    u16::from(day) * u16::from(BLOCKS_PER_DAY) + u16::from(self.start_block);
                (first..first + u16::from(self.block_count)).map(SlotId)
            })
            .collect()
    }

    /// 두 일정이 같은 시간 칸을 하나라도 함께 쓰는지.
    pub fn conflicts_with(&self, other: &Schedule) -> bool {
        let shares_day = self.days_mask & other.days_mask != 0;
        let self_end = u16::from(self.start_block) + u16::from(self.block_count);
        let other_end = u16::from(other.start_block) + u16::from(other.block_count);
        let overlaps =
            u16::from(self.start_block) < other_end && u16::from(other.start_block) < self_end;
        shares_day && overlaps
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MON: u8 = 0b000_0001;
    const TUE: u8 = 0b000_0010;
    const TUE_THU: u8 = 0b000_1010;
    const WEEKDAYS: u8 = 0b001_1111;

    fn ids(schedule: &Schedule) -> Vec<u16> {
        schedule.slots().into_iter().map(|s| s.0).collect()
    }

    #[test]
    fn tue_thu_10am_one_hour() {
        let schedule = Schedule::new(TUE_THU, 60, 6).unwrap();
        let expected: Vec<u16> = (204..=209).chain(492..=497).collect();
        assert_eq!(ids(&schedule), expected);
        assert_eq!(schedule.slots().len(), 12);
    }

    #[test]
    fn weekdays_daily_9am_one_hour_has_thirty_slots() {
        let schedule = Schedule::new(WEEKDAYS, 54, 6).unwrap();
        assert_eq!(schedule.slots().len(), 30);
    }

    #[test]
    fn same_day_overlapping_blocks_conflict() {
        let a = Schedule::new(MON, 60, 6).unwrap();
        let b = Schedule::new(MON, 63, 6).unwrap();
        assert!(a.conflicts_with(&b));
        assert!(b.conflicts_with(&a));
    }

    #[test]
    fn ten_fifty_class_overlaps_ten_oclock_class() {
        let ten_fifty = Schedule::new(MON, 65, 5).unwrap();
        let ten_oclock = Schedule::new(MON, 60, 6).unwrap();
        assert!(ten_fifty.conflicts_with(&ten_oclock));
    }

    #[test]
    fn adjacent_blocks_do_not_conflict() {
        let a = Schedule::new(MON, 60, 6).unwrap();
        let b = Schedule::new(MON, 66, 6).unwrap();
        assert!(!a.conflicts_with(&b));
        assert!(!b.conflicts_with(&a));
    }

    #[test]
    fn different_days_do_not_conflict() {
        let mon = Schedule::new(MON, 60, 6).unwrap();
        let tue = Schedule::new(TUE, 60, 6).unwrap();
        assert!(!mon.conflicts_with(&tue));
    }

    #[test]
    fn rejects_no_days() {
        assert_eq!(Schedule::new(0, 60, 6), Err(ScheduleError::NoDays));
    }

    #[test]
    fn rejects_invalid_day_bits() {
        assert_eq!(
            Schedule::new(0b1000_0000, 60, 6),
            Err(ScheduleError::InvalidDayBits)
        );
    }

    #[test]
    fn rejects_zero_length() {
        assert_eq!(Schedule::new(MON, 60, 0), Err(ScheduleError::ZeroLength));
    }

    #[test]
    fn rejects_past_midnight() {
        assert_eq!(Schedule::new(MON, 143, 2), Err(ScheduleError::PastMidnight));
    }
}
