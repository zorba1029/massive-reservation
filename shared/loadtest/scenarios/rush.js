// 오픈 폭주 시나리오. 세 흐름(평소 트래픽, 조회, 예약)을 함께 돌린다. 모든 phase가 같이 쓴다.
//
// 시간 순서: 준비(setup) → 로그인 구간(예약할 사용자가 나눠서 로그인) → 조용한 구간(조회와 평소 트래픽만) →
// 오픈과 함께 예약 폭주 → 일부 취소 → 빈자리 다시 잡기.
// 사용자가 받은 예약·취소 응답은 모두 기록으로 남기고(lib/client.js의 record), 검증 도구가 DB와 대조한다.
//
// 여러 단지: COMPLEXES=<n>이면 접속자(USERS, 합계)를 단지에 고르게 나눈다.
// RUSH_COMPLEXES=<m>이면 앞의 m개 단지만 예약 폭주를 내고, 나머지 단지는 조회와 평소 트래픽만 낸다.
//
// 부하 모델의 비율은 모두 [가정]이다(phase1/notes/PLAN.md 3장). 운영 기록을 받으면 바꾼다.
// 같은 SEED면 같은 사용자가 같은 반을 같은 시각에 시도한다.
import exec from 'k6/execution';
import http from 'k6/http';
import { sleep } from 'k6';
import { Counter, Rate, Trend } from 'k6/metrics';
import { arrivalDelayMs, loginAtMs, loginName, serverOffsetMs, vusFor } from '../lib/arrival.js';
import { api, codeOf, isUncertain, record, recordMeta } from '../lib/client.js';
import { pickDistinct, userRng, zipfSampler } from '../lib/random.js';
import { runSelfTest } from './selftest.js';

function num(name, fallback) {
  const raw = __ENV[name];
  return raw === undefined || raw === '' ? fallback : Number(raw);
}
function on(name) {
  return (__ENV[name] || 'on') !== 'off';
}

const BASE_URL = __ENV.BASE_URL || 'http://api:8080';
const PASSWORD = __ENV.PASSWORD || 'test-password';
const COMPLEXES = num('COMPLEXES', 1);
const QUICK_TIMEOUT_MS = num('QUICK_TIMEOUT_MS', 3000);
const CONFIG = {
  users: num('USERS', 1500), // 동시 접속자 (모든 단지의 합계)
  complexes: COMPLEXES,
  rush_complexes: num('RUSH_COMPLEXES', COMPLEXES), // 예약 폭주를 내는 단지 수(앞에서부터)
  users_per_complex: num('USERS_PER_COMPLEX', 3500), // 가상 데이터의 단지당 계정 수
  seed: num('SEED', 42),
  login_window_sec: num('LOGIN_WINDOW_SEC', 20), // 예약할 사용자가 나눠서 로그인하는 구간
  open_in_sec: num('OPEN_IN_SEC', 30), // 로그인 구간이 끝난 뒤 오픈까지(조회와 평소 트래픽만 있다)
  bg_rps: num('BG_RPS', 50), // 평소 트래픽 (모든 단지의 합계)
  browse_interval_sec: num('BROWSE_INTERVAL_SEC', 5), // 접속자 한 명의 잔여석 조회 간격
  wishes: num('WISHES', 3), // 희망 반 수
  zipf: num('ZIPF', 1.0), // 인기 쏠림 지수
  double_click_ratio: num('DOUBLE_CLICK_RATIO', 0.08), // 같은 요청을 겹쳐 보내는 사용자
  slow_ms: num('SLOW_MS', 3000), // 이보다 느리면 "느리다"고 느낀다
  slow_retry_ratio: num('SLOW_RETRY_RATIO', 0.3), // 느릴 때 새로 누르는 사용자
  cancel_after_sec: num('CANCEL_AFTER_SEC', 30), // 오픈 이 시간 뒤에 취소가 일어난다
  cancel_ratio: num('CANCEL_RATIO', 0.05), // 확정자 중 취소하는 비율
  regrab_sec: num('REGRAB_SEC', 15), // 취소 뒤 빈자리를 노리는 시간
  request_timeout_ms: num('REQUEST_TIMEOUT_MS', 10000), // 예약·취소·로그인의 시간 제한
  quick_timeout_ms: QUICK_TIMEOUT_MS, // 조회와 평소 트래픽의 시간 제한
  // 조회와 평소 트래픽의 가상 사용자를 이 응답 시간만큼 미리 만든다. 기본은 시간 제한만큼(전부 미리 만든다).
  steady_prealloc_ms: num('STEADY_PREALLOC_MS', QUICK_TIMEOUT_MS),
  browse: on('BROWSE'),
  reserve: on('RESERVE'),
  background: on('BACKGROUND'),
};

// 단지마다 평소 트래픽과 조회에 쓰는 계정 수. 예약 참여자와 겹치지 않는 계정을 쓴다.
// 준비 단계의 결과(토큰)는 모든 가상 사용자가 한 벌씩 갖는다. 규모가 커져도 메모리가 늘지 않도록 적게 둔다.
const BG_USERS_PER_COMPLEX = 5;
const BROWSE_USERS_PER_COMPLEX = 10;
// 한 번에 묶어 보내는 로그인 수(준비 단계).
const LOGIN_BATCH = 50;
// 오픈 이만큼 전까지 로그인을 끝내지 못한 사용자가 있으면 그 실행은 무효다.
const LOGIN_DEADLINE_BEFORE_OPEN_MS = 5000;
// 도착 모델의 가장 늦은 도착(11초)과 그 뒤 여유.
const ARRIVAL_WINDOW_SEC = 11;
const TAIL_SEC = 5;
// 오픈 뒤 이 시간까지를 "폭주 구간"으로 본다(평소 트래픽의 구간별 비교용).
const RUSH_WINDOW_MS = 15000;
// BUSY를 받았을 때 다시 시도하는 최대 횟수.
const BUSY_RETRIES = 2;
// 빈자리를 다시 볼 때의 간격.
const REGRAB_POLL_SEC = 5;
// 평소 트래픽의 구성 [가정]: 공지 60%, 내 정보 30%, 방문 기록 10%.
const BG_NOTICES = 60;
const BG_ME = 90;
// 조회의 구성 [가정]: 잔여석 90%, 반 목록 10%.
const BROWSE_AVAILABILITY = 90;

const AFTER_OPEN_SEC = Math.max(
  ARRIVAL_WINDOW_SEC + TAIL_SEC,
  CONFIG.cancel_after_sec + CONFIG.regrab_sec + TAIL_SEC,
);
const BEFORE_OPEN_SEC = CONFIG.login_window_sec + CONFIG.open_in_sec;
const TOTAL_SEC = BEFORE_OPEN_SEC + AFTER_OPEN_SEC;
const BROWSE_RPS = Math.max(1, Math.ceil(CONFIG.users / CONFIG.browse_interval_sec));

const sendLag = new Trend('send_lag_ms');
const timeToFinal = new Trend('time_to_final_ms');
const waitToFinal = new Trend('wait_to_final_ms');
// 첫 요청부터 결과까지를 결과별로 나눈 것: 자리를 잡은 사용자와, 희망 반이 모두 실패한 사용자.
const waitToConfirm = new Trend('wait_to_confirm_ms');
const waitToGiveUp = new Trend('wait_to_give_up_ms');
const loginMs = new Trend('login_ms');
const loginFailed = new Counter('login_failed');
// 시나리오 코드의 예외. 예외로 끝난 사용자는 흐름을 다 돌지 못했으므로 그 실행은 무효다.
const scriptErrors = new Counter('script_errors');
const userConfirmed = new Rate('user_confirmed');
const reserveCode = new Counter('reserve_code');
const cancelCode = new Counter('cancel_code');

const client = api(BASE_URL, CONFIG.request_timeout_ms, CONFIG.quick_timeout_ms);

// 일정한 속도로 요청을 내는 흐름.
// 최대 가상 사용자 수는 모든 요청이 시간 제한까지 걸려도 모자라지 않을 수다. 기본은 이 수를 전부 미리 만든다.
// 실행 중에 가상 사용자를 새로 만들면 그 작업이 CPU를 먹어, 서버가 느려질수록 부하 발생기도 밀린다
// (9,000명에서 확인: phase1/notes/plans/part-d-baseline-l0.md Task 2 Step 5). 대신 가상 사용자 하나가
// 메모리를 약 0.5MB 쓰므로 9,000명 규모는 Docker 메모리 24GB가 필요하다. 메모리가 모자란 장비에서는
// STEADY_PREALLOC_MS를 줄여 일부만 미리 만들 수 있다. 어느 쪽이든 누락이 생기면 그 실행은 무효다.
function steady(execName, rate) {
  const maxVUs = vusFor(rate, CONFIG.quick_timeout_ms);
  return {
    executor: 'constant-arrival-rate',
    exec: execName,
    rate,
    timeUnit: '1s',
    duration: `${TOTAL_SEC}s`,
    preAllocatedVUs: Math.min(maxVUs, vusFor(rate, CONFIG.steady_prealloc_ms)),
    maxVUs,
  };
}

function scenarios() {
  const result = {};
  if (CONFIG.background) result.background = steady('background', CONFIG.bg_rps);
  if (CONFIG.browse) result.browse = steady('browse', BROWSE_RPS);
  if (CONFIG.reserve) {
    result.reserve = {
      executor: 'per-vu-iterations',
      exec: 'reserve',
      vus: CONFIG.users,
      iterations: 1,
      maxDuration: `${TOTAL_SEC + 60}s`,
    };
  }
  return result;
}

// 임계값은 "실행이 유효한가"만 본다. 응답이 느린 것은 측정 결과이지 실패가 아니다.
// 값이 항상 참인 임계값(max>=0, count>=0, rate>=0)은 k6가 그 태그 조합의 수치를 요약에 남기게 하려는 것이다.
function thresholds() {
  const result = {
    send_lag_ms: ['p(99)<200'],
    dropped_iterations: ['count==0'],
    login_failed: ['count==0'],
    script_errors: ['count==0'],
  };
  for (const traffic of ['background', 'browse', 'reserve', 'login', 'setup']) {
    result[`http_req_duration{traffic:${traffic}}`] = ['max>=0'];
    result[`http_reqs{traffic:${traffic}}`] = ['count>=0'];
    result[`http_req_failed{traffic:${traffic}}`] = ['rate>=0'];
  }
  for (const period of ['login', 'pre', 'rush', 'post']) {
    result[`http_req_duration{traffic:background,period:${period}}`] = ['max>=0'];
    result[`http_req_failed{traffic:background,period:${period}}`] = ['rate>=0'];
    result[`http_req_duration{traffic:browse,period:${period}}`] = ['max>=0'];
    // 폭주하는 단지(hot:yes)와 그렇지 않은 단지(hot:no)를 나눠 본다(불변 조건 4).
    for (const hot of ['yes', 'no']) {
      result[`http_req_duration{traffic:background,period:${period},hot:${hot}}`] = ['max>=0'];
      result[`http_req_failed{traffic:background,period:${period},hot:${hot}}`] = ['rate>=0'];
    }
  }
  for (const code of [
    'CONFIRMED', 'SOLD_OUT', 'DUPLICATE', 'LIMIT_EXCEEDED', 'TIME_CONFLICT', 'NOT_OPEN', 'CLOSED',
    'BUSY', 'UNKNOWN', 'TIMEOUT', 'NETWORK', 'IDEMPOTENCY_KEY_REUSED', 'INTERNAL',
  ]) {
    result[`reserve_code{code:${code}}`] = ['count>=0'];
  }
  return result;
}

export const options = {
  summaryTrendStats: ['avg', 'min', 'med', 'max', 'p(90)', 'p(95)', 'p(99)'],
  setupTimeout: '300s',
  scenarios: scenarios(),
  thresholds: thresholds(),
};

function fail(message) {
  throw new Error(`rush: ${message}`);
}

// 단지의 계정 번호. 1번은 관리자, 그 뒤가 예약 참여자, 그 뒤가 평소 트래픽용, 조회용이다.
const PARTICIPANTS_PER_COMPLEX = Math.ceil(CONFIG.users / CONFIG.rush_complexes);
function participant(index) {
  const complexId = (index % CONFIG.rush_complexes) + 1;
  return { complexId, login: loginName(complexId, Math.floor(index / CONFIG.rush_complexes) + 2) };
}
function bgAccount(complexId, i) {
  return { complexId, login: loginName(complexId, PARTICIPANTS_PER_COMPLEX + 2 + i) };
}
function browseAccount(complexId, i) {
  return { complexId, login: loginName(complexId, PARTICIPANTS_PER_COMPLEX + 2 + BG_USERS_PER_COMPLEX + i) };
}

// 준비 단계의 로그인. 하나라도 실패하면 시작하지 않는다.
function loginAll(accounts) {
  const sessions = [];
  const failures = [];
  for (let start = 0; start < accounts.length; start += LOGIN_BATCH) {
    const chunk = accounts.slice(start, start + LOGIN_BATCH);
    const responses = http.batch(chunk.map((a) => client.loginRequest(a.login, PASSWORD)));
    for (let i = 0; i < chunk.length; i++) {
      const res = responses[i];
      if (res.status !== 200) {
        failures.push(`${chunk[i].login}: HTTP ${res.status}`);
      } else {
        sessions.push({ token: res.json('token'), id: res.json('user_id'), c: chunk[i].complexId });
      }
    }
  }
  if (failures.length > 0) {
    fail(`로그인 실패 ${failures.length}건 (예: ${failures.slice(0, 3).join(', ')}). 가상 데이터와 USERS_PER_COMPLEX를 확인한다`);
  }
  return sessions;
}

export function setup() {
  runSelfTest();
  if (CONFIG.rush_complexes < 1 || CONFIG.rush_complexes > CONFIG.complexes) {
    fail(`RUSH_COMPLEXES(${CONFIG.rush_complexes})는 1 이상 COMPLEXES(${CONFIG.complexes}) 이하여야 한다`);
  }
  // 관리자 1 + 참여자 + 평소 트래픽 계정 + 조회 계정이 계정 수 안에 들어와야 한다.
  const needed = 1 + PARTICIPANTS_PER_COMPLEX + BG_USERS_PER_COMPLEX + BROWSE_USERS_PER_COMPLEX;
  if (needed > CONFIG.users_per_complex) {
    fail(`단지당 계정이 ${needed}개 필요한데 USERS_PER_COMPLEX는 ${CONFIG.users_per_complex}개다. USERS, COMPLEXES, RUSH_COMPLEXES, USERS_PER_COMPLEX를 확인한다`);
  }
  const offsetMs = serverOffsetMs(BASE_URL);
  const complexIds = Array.from({ length: CONFIG.complexes }, (_, i) => i + 1);

  // 단지별 관리자, 회차, 반 목록.
  const admins = loginAll(complexIds.map((c) => ({ complexId: c, login: loginName(c, 1) })));
  const complexes = {};
  for (const admin of admins) {
    const round = client.currentRound(admin.token);
    if (round.status !== 200) fail(`단지 ${admin.c}의 회차를 읽을 수 없다: HTTP ${round.status}`);
    const roundId = round.json('round_id');
    const classes = client.classes(admin.token, roundId, 'setup');
    if (classes.status !== 200) fail(`단지 ${admin.c}의 반 목록을 읽을 수 없다: HTTP ${classes.status}`);
    // 반 ID 순서를 인기 순위로 쓴다(가장 작은 ID가 가장 인기 있는 반).
    const classIds = classes.json('classes').map((c) => c.class_id);
    if (classIds.length === 0) fail(`단지 ${admin.c}에 반이 없다`);
    complexes[admin.c] = { roundId, classIds };
  }

  // 평소 트래픽과 조회에 쓸 계정만 여기서 로그인한다. 예약할 사용자는 로그인 구간에 각자 로그인한다.
  const bgAccounts = [];
  const browseAccounts = [];
  for (const c of complexIds) {
    for (let i = 0; i < BG_USERS_PER_COMPLEX; i++) bgAccounts.push(bgAccount(c, i));
    for (let i = 0; i < BROWSE_USERS_PER_COMPLEX; i++) browseAccounts.push(browseAccount(c, i));
  }
  const bg = loginAll(bgAccounts);
  const browse = loginAll(browseAccounts);

  // 시각은 모두 서버 시계 기준이다. 준비가 끝난 지금부터 센다.
  const startMs = Math.round(Date.now() + offsetMs);
  const loginEndMs = startMs + CONFIG.login_window_sec * 1000;
  const openAtMs = loginEndMs + CONFIG.open_in_sec * 1000;
  for (const admin of admins) {
    const res = client.setSchedule(admin.token, complexes[admin.c].roundId, openAtMs, openAtMs + 3600 * 1000);
    if (res.status !== 200) fail(`단지 ${admin.c}의 오픈 시각을 설정할 수 없다: HTTP ${res.status}`);
  }

  // 멱등 키 앞에 붙는 실행 ID. 같은 DB에 다시 돌려도 이전 실행의 키와 겹치지 않는다.
  const runId = `r${Date.now().toString(36)}`;
  recordMeta({
    run_id: runId,
    start_ms: startMs,
    login_end_ms: loginEndMs,
    open_at_ms: openAtMs,
    clock_offset_ms: Math.round(offsetMs),
    total_sec: TOTAL_SEC,
    browse_rps: BROWSE_RPS,
    participants_per_complex: PARTICIPANTS_PER_COMPLEX,
    config: CONFIG,
  });
  return { offsetMs, startMs, loginEndMs, openAtMs, runId, complexes, bg, browse };
}

function serverNow(data) {
  return Date.now() + data.offsetMs;
}

function sleepUntil(data, serverMs) {
  const remaining = serverMs - serverNow(data);
  if (remaining > 0) sleep(remaining / 1000);
}

function periodOf(data) {
  const now = serverNow(data);
  if (now < data.loginEndMs) return 'login';
  if (now < data.openAtMs) return 'pre';
  return now - data.openAtMs < RUSH_WINDOW_MS ? 'rush' : 'post';
}

// 요청에 붙일 태그: 시간 구간과, 그 단지가 예약 폭주를 내는 단지인지.
function tagsFor(data, complexId) {
  return { period: periodOf(data), hot: complexId <= CONFIG.rush_complexes ? 'yes' : 'no' };
}

// 흐름을 실행하고, 예외가 나면 세고 다시 던진다(k6가 로그에 남긴다).
function guarded(flow, data) {
  try {
    flow(data);
  } catch (e) {
    scriptErrors.add(1);
    throw e;
  }
}

// 평소 트래픽: 예약과 무관한 요청. 폭주가 이 요청들에 번지는지를 본다.
export function background(data) {
  guarded(backgroundFlow, data);
}

function backgroundFlow(data) {
  const i = exec.scenario.iterationInTest;
  const user = data.bg[i % data.bg.length];
  const tags = tagsFor(data, user.c);
  const pick = (i * 7919) % 100;
  if (pick < BG_NOTICES) {
    client.notices(user.token, tags);
  } else if (pick < BG_ME) {
    client.me(user.token, tags);
  } else {
    client.visit(user.token, tags);
  }
}

// 조회: 접속자들이 잔여석을 주기적으로 새로 고친다. 조회용 계정의 토큰을 돌려 쓴다
// (서버가 하는 일은 누가 조회하든 같다 [가정]).
export function browse(data) {
  guarded(browseFlow, data);
}

function browseFlow(data) {
  const i = exec.scenario.iterationInTest;
  const user = data.browse[i % data.browse.length];
  const roundId = data.complexes[user.c].roundId;
  const tags = tagsFor(data, user.c);
  if ((i * 7919) % 100 < BROWSE_AVAILABILITY) {
    client.availability(user.token, roundId, 'browse', tags);
  } else {
    client.classes(user.token, roundId, 'browse', tags);
  }
}

// 이 가상 사용자의 계정으로 로그인한다. 로그인 구간 안의 정해진 시점에 한다.
// 실패하거나 오픈 직전까지 끝내지 못하면 전체 실행을 멈춘다(부하가 조용히 줄어든 채로 재지 않는다).
function loginSelf(data, index) {
  const who = participant(index);
  sleepUntil(data, data.startMs + loginAtMs(CONFIG.seed, index, CONFIG.login_window_sec * 1000));
  const res = client.login(who.login, PASSWORD, { period: 'login' });
  loginMs.add(res.timings.duration);
  if (res.status !== 200) {
    loginFailed.add(1);
    exec.test.abort(`rush: 로그인 실패 (${who.login}: HTTP ${res.status}). 가상 데이터와 USERS_PER_COMPLEX를 확인한다`);
    return null;
  }
  if (serverNow(data) > data.openAtMs - LOGIN_DEADLINE_BEFORE_OPEN_MS) {
    loginFailed.add(1);
    exec.test.abort(`rush: 로그인이 오픈 ${LOGIN_DEADLINE_BEFORE_OPEN_MS / 1000}초 전까지 끝나지 않았다 (${who.login}). LOGIN_WINDOW_SEC나 OPEN_IN_SEC를 늘린다`);
    return null;
  }
  return { token: res.json('token'), id: res.json('user_id'), c: who.complexId };
}

// 한 사용자의 예약 흐름에서 쓰는 상태.
function newSession(data, index, user) {
  return {
    data,
    index,
    user,
    roundId: data.complexes[user.c].roundId,
    seq: 0,
    keys: 0,
    behave: userRng(CONFIG.seed, index, 3),
    confirmed: null, // { classId, reservationId }
  };
}

// 작업마다 새 멱등 키를 쓴다. 같은 작업을 다시 보낼 때만 같은 키를 쓴다.
function newKey(session) {
  session.keys += 1;
  return `${session.data.runId}-s${CONFIG.seed}-${session.index}-${session.keys}`;
}

function note(session, evt, classId, key, res, sentAt) {
  const code = codeOf(res);
  session.seq += 1;
  record(evt, session.user, classId, key, res, code, session.seq, sentAt);
  (evt === 'reserve' ? reserveCode : cancelCode).add(1, { code });
  return code;
}

function sendReserve(session, classId, key, doubled) {
  const sentAt = serverNow(session.data);
  if (!doubled) {
    const res = client.reserve(session.user.token, session.roundId, classId, key);
    return { res, code: note(session, 'reserve', classId, key, res, sentAt) };
  }
  // 겹쳐 누르기: 같은 키의 요청 두 개를 동시에 보낸다.
  const request = {
    method: 'POST',
    url: client.reserveUrl(session.roundId, classId),
    body: null,
    params: client.reserveParams(session.user.token, key),
  };
  const [first, second] = http.batch([request, request]);
  const firstCode = note(session, 'reserve', classId, key, first, sentAt);
  const secondCode = note(session, 'reserve', classId, key, second, sentAt);
  if (firstCode === 'CONFIRMED' || secondCode !== 'CONFIRMED') return { res: first, code: firstCode };
  return { res: second, code: secondCode };
}

// 반 하나를 예약해 본다. 확정되면 session.confirmed를 채운다.
function attempt(session, classId, doubled) {
  let key = newKey(session);
  let busyLeft = BUSY_RETRIES;
  let sameKeyLeft = 1;
  let slowLeft = 1;
  let double = doubled;
  for (;;) {
    const { res, code } = sendReserve(session, classId, key, double);
    double = false;
    if (code === 'CONFIRMED') {
      session.confirmed = { classId, reservationId: res.json('reservation_id') };
      return;
    }
    if (code === 'BUSY' && busyLeft > 0) {
      // 서버가 알려 준 시간에 0~1초를 더해 기다렸다가 새 요청으로 다시 시도한다.
      busyLeft -= 1;
      const retryAfter = Number(res.headers['Retry-After']) || 1;
      sleep(retryAfter + session.behave());
      key = newKey(session);
      continue;
    }
    if (isUncertain(res, code) && sameKeyLeft > 0) {
      // 결과를 모른다. 같은 키로 다시 보내 결과를 확인한다(이중 예약이 되지 않는다).
      sameKeyLeft -= 1;
      continue;
    }
    if (res.timings.duration > CONFIG.slow_ms && slowLeft > 0 && session.behave() < CONFIG.slow_retry_ratio) {
      // 느려서 새로 고치고 다시 누르는 사용자. 새 작업이므로 새 키다.
      slowLeft -= 1;
      key = newKey(session);
      continue;
    }
    return;
  }
}

function cancel(session) {
  const { classId, reservationId } = session.confirmed;
  const key = newKey(session);
  for (let tries = 0; tries < 2; tries++) {
    const sentAt = serverNow(session.data);
    const res = client.cancel(session.user.token, reservationId, key);
    const code = note(session, 'cancel', classId, key, res, sentAt);
    if (code === 'CANCELLED') {
      session.confirmed = null;
      return;
    }
    // 결과를 모를 때만 같은 키로 한 번 더 보낸다.
    if (!isUncertain(res, code)) return;
  }
}

// 예약: 사용자마다 정해진 시각에 첫 요청을 보낸다. 서버가 느려져도 첫 요청의 시각은 바뀌지 않는다.
export function reserve(data) {
  guarded(reserveFlow, data);
}

function reserveFlow(data) {
  // VU 번호(__VU)는 모든 흐름이 함께 쓰므로 계정 번호로 쓸 수 없다. 이 흐름 안의 순번을 쓴다.
  const index = exec.scenario.iterationInTest; // 0 .. USERS-1
  const user = loginSelf(data, index);
  if (!user) return;
  const session = newSession(data, index, user);
  const classIds = data.complexes[user.c].classIds;
  const sampler = zipfSampler(classIds.length, CONFIG.zipf);
  const wishes = pickDistinct(
    sampler,
    userRng(CONFIG.seed, index, 2),
    Math.min(CONFIG.wishes, classIds.length),
  ).map((rank) => classIds[rank]);
  const delayMs = arrivalDelayMs(userRng(CONFIG.seed, index, 1)());
  const doubleClick = session.behave() < CONFIG.double_click_ratio;
  const willCancel = session.behave() < CONFIG.cancel_ratio;

  sleepUntil(data, data.openAtMs + delayMs);
  sendLag.add(serverNow(data) - (data.openAtMs + delayMs));

  // 희망 순서대로 시도하고, 하나를 잡으면 멈춘다.
  for (let i = 0; i < wishes.length && !session.confirmed; i++) {
    attempt(session, wishes[i], i === 0 && doubleClick);
  }
  // 오픈 기준(도착 시각 포함)과 그 사용자의 첫 요청 기준(기다린 시간)을 함께 남긴다.
  timeToFinal.add(serverNow(data) - data.openAtMs);
  const waited = serverNow(data) - (data.openAtMs + delayMs);
  waitToFinal.add(waited);
  (session.confirmed ? waitToConfirm : waitToGiveUp).add(waited);
  userConfirmed.add(session.confirmed ? 1 : 0);

  // 취소: 확정자 중 일부가 마음을 바꾼다. 취소한 사용자는 떠난다.
  const cancelAtMs = data.openAtMs + CONFIG.cancel_after_sec * 1000;
  sleepUntil(data, cancelAtMs + session.behave() * 1000);
  if (session.confirmed) {
    if (willCancel) cancel(session);
    return;
  }

  // 빈자리 다시 잡기: 못 잡은 사용자가 잔여석을 보다가 희망 반에 자리가 나면 한 번 시도한다.
  const endMs = cancelAtMs + CONFIG.regrab_sec * 1000;
  let tried = false;
  while (!tried && serverNow(data) < endMs) {
    // 잔여석을 읽어야 하므로 본문을 받는다.
    const res = client.availability(user.token, session.roundId, 'browse', tagsFor(data, user.c), true);
    if (res.status === 200) {
      const remaining = {};
      for (const c of res.json('classes')) remaining[c.class_id] = c.remaining;
      const open = wishes.find((classId) => remaining[classId] > 0);
      if (open !== undefined) {
        attempt(session, open, false);
        tried = true;
      }
    }
    if (!tried) sleep(REGRAB_POLL_SEC * (0.5 + session.behave()));
  }
}

function value(data, name, field) {
  const metric = data.metrics[name];
  if (!metric || metric.values[field] === undefined) return '(없음)';
  return Number(metric.values[field]).toFixed(field === 'rate' ? 4 : 1);
}

export function handleSummary(data) {
  const failed = Object.keys(data.metrics)
    .filter((name) => data.metrics[name].thresholds)
    .filter((name) => Object.values(data.metrics[name].thresholds).some((t) => !t.ok));
  // 준비 단계(setup)에서 멈추면 요청이 하나도 없어 기준을 모두 통과한 것처럼 보인다.
  if (!data.setup_data) failed.unshift('준비 단계에서 멈춤');
  const text = [
    '',
    `규모: 접속자 ${CONFIG.users}, 단지 ${CONFIG.complexes}(폭주 ${CONFIG.rush_complexes}), 평소 ${CONFIG.bg_rps}/s, 조회 ${BROWSE_RPS}/s, 초깃값 ${CONFIG.seed}`,
    `확정을 얻은 사용자 비율(취소 전): ${value(data, 'user_confirmed', 'rate')}`,
    `오픈부터 최종 결과까지(ms): p50 ${value(data, 'time_to_final_ms', 'med')}, p99 ${value(data, 'time_to_final_ms', 'p(99)')}`,
    `첫 요청부터 최종 결과까지(ms): p50 ${value(data, 'wait_to_final_ms', 'med')}, p99 ${value(data, 'wait_to_final_ms', 'p(99)')}`,
    `자리를 잡은 사용자의 대기(ms): 최소 ${value(data, 'wait_to_confirm_ms', 'min')}, 평균 ${value(data, 'wait_to_confirm_ms', 'avg')}, 최대 ${value(data, 'wait_to_confirm_ms', 'max')}`,
    `예약 응답(ms): p50 ${value(data, 'http_req_duration{traffic:reserve}', 'med')}, p99 ${value(data, 'http_req_duration{traffic:reserve}', 'p(99)')}`,
    `조회 응답(ms): p99 ${value(data, 'http_req_duration{traffic:browse}', 'p(99)')}`,
    `평소 트래픽 p99(ms): 오픈 전 ${value(data, 'http_req_duration{traffic:background,period:pre}', 'p(99)')}, 폭주 ${value(data, 'http_req_duration{traffic:background,period:rush}', 'p(99)')}`,
    `전송 지연 p99(ms): ${value(data, 'send_lag_ms', 'p(99)')}, 로그인 p99(ms): ${value(data, 'login_ms', 'p(99)')}, 가상 사용자 최대: ${value(data, 'vus_max', 'max')}`,
    failed.length === 0 ? '실행 유효성: 통과' : `실행 유효성 실패: ${failed.join(', ')}`,
    '',
  ].join('\n');
  const summary = Object.assign({}, data, { run_config: CONFIG });
  // 로그인 토큰이 들어 있는 준비 데이터는 파일에 남기지 않는다.
  delete summary.setup_data;
  return { '/loadtest/out/summary.json': JSON.stringify(summary, null, 2), stdout: text };
}
