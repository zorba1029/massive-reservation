//! DB 없이 메모리에서 가상 데이터를 만든다. ID를 직접 정해 결과가 결정적이다.

use domain::slot::{Schedule, ScheduleError};
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};

use crate::config::SeedConfig;

#[derive(Debug, Clone, PartialEq)]
pub struct ComplexRow {
    pub id: u64,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UserRow {
    pub id: u64,
    pub complex_id: u64,
    pub login: String,
    pub dong: String,
    pub ho: String,
    pub name: String,
    /// 단지의 첫 번째 사용자가 관리자다.
    pub is_admin: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NamedRow {
    pub id: u64,
    pub complex_id: u64,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RoundRow {
    pub id: u64,
    pub complex_id: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ClassRow {
    pub id: u64,
    pub complex_id: u64,
    pub round_id: u64,
    pub course_id: u64,
    pub instructor_id: u64,
    pub schedule: Schedule,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ClassSlotRow {
    pub class_id: u64,
    pub slot_id: u16,
    pub complex_id: u64,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Generated {
    pub complexes: Vec<ComplexRow>,
    pub users: Vec<UserRow>,
    pub courses: Vec<NamedRow>,
    pub instructors: Vec<NamedRow>,
    pub rounds: Vec<RoundRow>,
    pub classes: Vec<ClassRow>,
    pub class_slots: Vec<ClassSlotRow>,
    /// 공지. `name`이 제목이다.
    pub notices: Vec<NamedRow>,
}

const COURSE_NAMES: [&str; 10] = [
    "요가",
    "필라테스",
    "수영",
    "골프",
    "헬스",
    "탁구",
    "서예",
    "영어 회화",
    "바둑",
    "줌바",
];

/// 요일 패턴: 주 2회(화·목), 주 3회(월·수·금), 매일(월~금).
const DAY_PATTERNS: [u8; 3] = [0b000_1010, 0b001_0101, 0b001_1111];
/// 수업 시작 칸의 범위: 06:00 ~ 20:30.
const FIRST_START_BLOCK: u8 = 36;
const LAST_START_BLOCK: u8 = 123;
/// 수업 길이: 50분 또는 1시간.
const BLOCK_COUNTS: [u8; 2] = [5, 6];
/// 한 동의 세대 수(동·호수 표기용).
const UNITS_PER_DONG: u64 = 100;

/// 한 단지의 n번째 사용자 로그인 이름. 부하 발생기도 같은 규칙을 쓴다.
pub fn login_name(complex_id: u64, n: u64) -> String {
    format!("c{complex_id}_u{n}")
}

/// 설정대로 가상 데이터를 만든다. 같은 설정이면 항상 같은 결과가 나온다.
pub fn generate(cfg: &SeedConfig) -> Result<Generated, ScheduleError> {
    let mut rng = StdRng::seed_from_u64(cfg.seed);
    let mut out = Generated::default();

    for complex_id in 1..=cfg.complexes {
        let base = complex_id - 1;
        out.complexes.push(ComplexRow {
            id: complex_id,
            name: format!("가상 단지 {complex_id}"),
        });

        for n in 1..=cfg.users_per_complex {
            out.users.push(UserRow {
                id: base * cfg.users_per_complex + n,
                complex_id,
                login: login_name(complex_id, n),
                dong: (101 + (n - 1) / UNITS_PER_DONG).to_string(),
                ho: (101 + (n - 1) % UNITS_PER_DONG).to_string(),
                name: format!("입주민 {n}"),
                is_admin: n == 1,
            });
        }

        let course_base = base * cfg.courses_per_complex;
        for k in 0..cfg.courses_per_complex {
            let base_name = COURSE_NAMES[(k % COURSE_NAMES.len() as u64) as usize];
            let round = k / COURSE_NAMES.len() as u64 + 1;
            out.courses.push(NamedRow {
                id: course_base + k + 1,
                complex_id,
                name: format!("{base_name} {round}"),
            });
        }

        let instructor_base = base * cfg.instructors_per_complex;
        for i in 0..cfg.instructors_per_complex {
            out.instructors.push(NamedRow {
                id: instructor_base + i + 1,
                complex_id,
                name: format!("강사 {}", i + 1),
            });
        }

        let notice_base = base * cfg.notices_per_complex;
        for i in 0..cfg.notices_per_complex {
            out.notices.push(NamedRow {
                id: notice_base + i + 1,
                complex_id,
                name: format!("공지 {}", i + 1),
            });
        }

        // 단지마다 회차 하나. 회차 ID는 단지 ID와 같다.
        let round_id = complex_id;
        out.rounds.push(RoundRow {
            id: round_id,
            complex_id,
        });

        let class_base = base * cfg.classes_per_complex;
        for j in 0..cfg.classes_per_complex {
            let class_id = class_base + j + 1;
            let days_mask = DAY_PATTERNS[rng.random_range(0..DAY_PATTERNS.len())];
            let start_block = rng.random_range(FIRST_START_BLOCK..=LAST_START_BLOCK);
            let block_count = BLOCK_COUNTS[rng.random_range(0..BLOCK_COUNTS.len())];
            let schedule = Schedule::new(days_mask, start_block, block_count)?;
            for slot in schedule.slots() {
                out.class_slots.push(ClassSlotRow {
                    class_id,
                    slot_id: slot.0,
                    complex_id,
                });
            }
            out.classes.push(ClassRow {
                id: class_id,
                complex_id,
                round_id,
                // 반을 강좌들에 고르게 나눈다. 강좌 수 ≤ 반 수이므로 강좌마다 반이 하나 이상 생긴다.
                course_id: course_base + j % cfg.courses_per_complex + 1,
                instructor_id: instructor_base
                    + rng.random_range(0..cfg.instructors_per_complex)
                    + 1,
                schedule,
            });
        }
    }
    Ok(out)
}
