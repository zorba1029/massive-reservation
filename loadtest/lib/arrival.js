// 도착 시각 모델과 서버 시각 보정. 모든 부하 시나리오가 함께 쓴다.
import http from 'k6/http';
import { sleep } from 'k6';

// 부하 발생기의 시계가 아니라 서버의 시계로 오픈 시각을 맞추기 위해,
// 서버 시각과 이 장비 시각의 차이(ms)를 잰다. 여러 번 재서 중앙값을 쓴다.
export function serverOffsetMs(baseUrl) {
  const samples = [];
  for (let i = 0; i < 5; i++) {
    const before = Date.now();
    const res = http.get(`${baseUrl}/api/v1/time`, { tags: { traffic: 'setup' } });
    const after = Date.now();
    if (res.status !== 200) {
      throw new Error(`서버 시각을 읽을 수 없다: HTTP ${res.status}`);
    }
    samples.push(res.json('server_time_ms') - (before + after) / 2);
  }
  samples.sort((a, b) => a - b);
  return samples[Math.floor(samples.length / 2)];
}

// 도착 모델(PLAN.md 4장) [가정]: 접속자의 70%가 첫 1초에, 나머지가 이후 10초에 고르게 도착한다.
const FIRST_SECOND_RATIO = 0.7;
const FIRST_WINDOW_MS = 1000;
const REST_WINDOW_MS = 10000;

// 오픈 시각 이후 사용자가 도착하기까지의 지연(ms). rand는 [0, 1)의 난수다.
export function arrivalDelayMs(rand) {
  if (rand < FIRST_SECOND_RATIO) {
    return (rand / FIRST_SECOND_RATIO) * FIRST_WINDOW_MS;
  }
  return FIRST_WINDOW_MS + ((rand - FIRST_SECOND_RATIO) / (1 - FIRST_SECOND_RATIO)) * REST_WINDOW_MS;
}

// 서버 시각 기준으로 openAtMs + delayMs가 될 때까지 기다린다.
export function waitUntilOpen(openAtMs, offsetMs, delayMs) {
  const remaining = openAtMs + delayMs - (Date.now() + offsetMs);
  if (remaining > 0) {
    sleep(remaining / 1000);
  }
}

// 가상 데이터 생성기와 같은 로그인 이름 규칙.
export function loginName(complexId, n) {
  return `c${complexId}_u${n}`;
}
