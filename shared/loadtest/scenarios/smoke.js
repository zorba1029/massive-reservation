// 부하 테스트 골격. 세 흐름(평소 트래픽, 조회, 예약)을 함께 돌린다.
// Part A에서는 각 흐름이 자리만 잡고 가벼운 요청을 보낸다. 실제 요청은 Part B 이후에 채운다.
import exec from 'k6/execution';
import http from 'k6/http';
import { Trend } from 'k6/metrics';
import { arrivalDelayMs, loginName, serverOffsetMs, waitUntilOpen } from '../lib/arrival.js';

const BASE_URL = __ENV.BASE_URL || 'http://api:8080';
const USERS = Number(__ENV.USERS || 1500); // 동시 접속자
const COMPLEXES = Number(__ENV.COMPLEXES || 1);
const USERS_PER_COMPLEX = Number(__ENV.USERS_PER_COMPLEX || 3500); // 가상 데이터의 단지당 계정 수
const OPEN_IN_SEC = Number(__ENV.OPEN_IN_SEC || 10); // 테스트 시작 후 오픈까지
const BG_RPS = Number(__ENV.BG_RPS || 50); // 평소 트래픽 [가정]
const BROWSE_INTERVAL_SEC = Number(__ENV.BROWSE_INTERVAL_SEC || 5);

// 도착 모델의 가장 늦은 도착(11초) 뒤 여유 5초까지 돌린다.
const ARRIVAL_WINDOW_SEC = 11;
const TOTAL_SEC = OPEN_IN_SEC + ARRIVAL_WINDOW_SEC + 5;
// 접속자마다 BROWSE_INTERVAL_SEC에 한 번 조회하는 것을 합친 초당 조회 수.
const BROWSE_RPS = Math.max(1, Math.ceil(USERS / BROWSE_INTERVAL_SEC));

const sendLag = new Trend('send_lag_ms');

export const options = {
  summaryTrendStats: ['avg', 'min', 'med', 'max', 'p(90)', 'p(95)', 'p(99)'],
  scenarios: {
    background: {
      executor: 'constant-arrival-rate',
      exec: 'background',
      rate: BG_RPS,
      timeUnit: '1s',
      duration: `${TOTAL_SEC}s`,
      preAllocatedVUs: 20,
      maxVUs: 200,
    },
    browse: {
      executor: 'constant-arrival-rate',
      exec: 'browse',
      rate: BROWSE_RPS,
      timeUnit: '1s',
      duration: `${TOTAL_SEC}s`,
      preAllocatedVUs: 50,
      maxVUs: 1000,
    },
    reserve: {
      executor: 'per-vu-iterations',
      exec: 'reserve',
      vus: USERS,
      iterations: 1,
      maxDuration: `${TOTAL_SEC}s`,
    },
  },
  thresholds: {
    http_req_failed: ['rate<0.001'],
    'http_req_duration{traffic:background}': ['p(99)<200'],
    'http_req_duration{traffic:browse}': ['p(99)<1000'],
    'http_req_duration{traffic:reserve}': ['p(99)<1000'],
    'http_reqs{traffic:background}': ['count>0'],
    'http_reqs{traffic:browse}': ['count>0'],
    'http_reqs{traffic:reserve}': [`count>=${USERS}`],
    send_lag_ms: ['p(99)<100'],
    dropped_iterations: ['count==0'],
  },
};

function params(kind) {
  return { headers: { 'X-Traffic-Kind': kind }, tags: { traffic: kind } };
}

// 도착 모델이 PLAN.md 4장의 분포(첫 1초에 70%, 나머지는 이후 10초)를 따르는지 확인한다.
function checkArrivalModel() {
  const samples = 10000;
  let withinFirstSecond = 0;
  let max = 0;
  for (let i = 0; i < samples; i++) {
    const delay = arrivalDelayMs(Math.random());
    if (delay < 1000) withinFirstSecond++;
    if (delay > max) max = delay;
  }
  const ratio = withinFirstSecond / samples;
  if (ratio < 0.68 || ratio > 0.72 || max >= 11000) {
    throw new Error(`도착 모델이 분포를 벗어났다: 첫 1초 비율 ${ratio}, 최대 ${max}ms`);
  }
}

export function setup() {
  checkArrivalModel();
  // 접속자를 단지에 고르게 나눴을 때 단지당 접속자가 가상 데이터의 계정 수를 넘으면, 없는 계정으로 로그인하게 된다.
  const usersPerComplex = Math.ceil(USERS / COMPLEXES);
  if (usersPerComplex > USERS_PER_COMPLEX) {
    throw new Error(
      `단지당 접속자 ${usersPerComplex}명이 단지당 계정 수 ${USERS_PER_COMPLEX}개를 넘는다. USERS, COMPLEXES, USERS_PER_COMPLEX를 확인한다`,
    );
  }
  const offsetMs = serverOffsetMs(BASE_URL);
  console.log(`서버와의 시계 차이: ${offsetMs.toFixed(1)}ms`);
  // 오픈 시각은 서버 시계 기준이다.
  const openAtMs = Date.now() + offsetMs + OPEN_IN_SEC * 1000;
  return { offsetMs, openAtMs };
}

// 평소 트래픽: 예약과 무관한 요청. Part B 이후에 평소 기능 API로 바꾼다.
export function background() {
  http.get(`${BASE_URL}/healthz`, params('background'));
}

// 조회: 강좌 목록과 잔여석. Part B 이후에 잔여석 조회로 바꾼다.
export function browse() {
  http.get(`${BASE_URL}/api/v1/time`, params('browse'));
}

// 예약: 사용자마다 정해진 시각에 첫 요청을 보낸다. 응답이 느려져도 첫 요청의 시각은 바뀌지 않는다.
export function reserve(data) {
  // 이 가상 사용자의 계정. Part C에서 로그인에 쓴다.
  // VU 번호(__VU)는 모든 시나리오가 함께 쓰므로 계정 번호로 쓸 수 없다. 이 시나리오 안의 순번을 쓴다.
  const index = exec.scenario.iterationInTest; // 0 .. USERS-1
  const complexId = (index % COMPLEXES) + 1;
  const login = loginName(complexId, Math.floor(index / COMPLEXES) + 1);
  const delayMs = arrivalDelayMs(Math.random());
  waitUntilOpen(data.openAtMs, data.offsetMs, delayMs);
  sendLag.add(Date.now() + data.offsetMs - (data.openAtMs + delayMs));
  // 예약 시도 — Part C에서 로그인(login)과 실제 예약 요청으로 채운다.
  const request = params('reserve');
  request.headers['X-Load-User'] = login;
  http.get(`${BASE_URL}/api/v1/time`, request);
}

function line(data, name, field) {
  const metric = data.metrics[name];
  if (!metric || metric.values[field] === undefined) return `${name} ${field}: (없음)`;
  return `${name} ${field}: ${Number(metric.values[field]).toFixed(2)}`;
}

export function handleSummary(data) {
  const failed = Object.keys(data.metrics)
    .filter((name) => data.metrics[name].thresholds)
    .filter((name) => Object.values(data.metrics[name].thresholds).some((t) => !t.ok));
  const text = [
    `규모: 접속자 ${USERS}, 단지 ${COMPLEXES}, 평소 ${BG_RPS}/s, 조회 ${BROWSE_RPS}/s`,
    line(data, 'http_reqs', 'count'),
    line(data, 'http_req_failed', 'rate'),
    line(data, 'http_req_duration', 'p(99)'),
    line(data, 'http_req_duration{traffic:background}', 'p(99)'),
    line(data, 'http_req_duration{traffic:reserve}', 'p(99)'),
    line(data, 'http_reqs{traffic:reserve}', 'count'),
    line(data, 'send_lag_ms', 'p(99)'),
    failed.length === 0 ? '임계값: 모두 통과' : `임계값 실패: ${failed.join(', ')}`,
    '',
  ].join('\n');
  return { '/loadtest/out/summary.json': JSON.stringify(data, null, 2), stdout: text };
}
