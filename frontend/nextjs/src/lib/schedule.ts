// 반의 일정을 화면 문구로 바꾼다. 일정은 요일 비트와 10분 칸 번호로 온다.

const DAY_NAMES = ["월", "화", "수", "목", "금", "토", "일"];
const BLOCK_MINUTES = 10;
const MINUTES_PER_HOUR = 60;
/// 이 길이 이상 이어지는 요일은 "월~금"처럼 범위로 쓴다.
const MIN_RANGE_LENGTH = 3;

/** 요일 비트(bit0 = 월 … bit6 = 일)를 "화·목", "월~금"처럼 바꾼다. */
export function formatDays(daysMask: number): string {
  const days = DAY_NAMES.map((_, index) => index).filter((index) => (daysMask & (1 << index)) !== 0);
  if (days.length === 0) return "";
  const first = days[0];
  const last = days[days.length - 1];
  const contiguous = last - first + 1 === days.length;
  if (contiguous && days.length >= MIN_RANGE_LENGTH) {
    return `${DAY_NAMES[first]}~${DAY_NAMES[last]}`;
  }
  return days.map((index) => DAY_NAMES[index]).join("·");
}

function clock(block: number): string {
  const minutes = block * BLOCK_MINUTES;
  const hh = String(Math.floor(minutes / MINUTES_PER_HOUR)).padStart(2, "0");
  const mm = String(minutes % MINUTES_PER_HOUR).padStart(2, "0");
  return `${hh}:${mm}`;
}

/** 시작 칸과 길이를 "10:00~11:00"처럼 바꾼다. */
export function formatTime(startBlock: number, blockCount: number): string {
  return `${clock(startBlock)}~${clock(startBlock + blockCount)}`;
}

/** 남은 시간(ms)을 "1분 5초"처럼 바꾼다. 지났으면 "오픈". */
export function formatCountdown(ms: number): string {
  if (ms <= 0) return "오픈";
  const totalSeconds = Math.ceil(ms / 1000);
  const hours = Math.floor(totalSeconds / 3600);
  const minutes = Math.floor((totalSeconds % 3600) / 60);
  const seconds = totalSeconds % 60;
  if (hours > 0) return `${hours}시간 ${minutes}분`;
  if (minutes > 0) return `${minutes}분 ${seconds}초`;
  return `${seconds}초`;
}

/**
 * 서버 시각 − 이 기기의 시각(ms). 요청을 보낸 시각과 응답을 받은 시각의 가운데를 기준으로 삼아
 * 통신에 걸린 시간의 영향을 줄인다.
 */
export function clockOffsetMs(requestedAtMs: number, receivedAtMs: number, serverTimeMs: number): number {
  return serverTimeMs - (requestedAtMs + receivedAtMs) / 2;
}
