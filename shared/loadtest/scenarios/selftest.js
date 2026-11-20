// 부하 발생기의 자체 검사. HTTP 요청 없이 난수, 인기 쏠림 분포, 도착 모델을 확인한다.
// 실패하면 setup()이 예외를 던져 0이 아닌 코드로 끝난다. 실행: make loadtest-selftest
import { arrivalDelayMs, loginAtMs, vusFor } from '../lib/arrival.js';
import { pickDistinct, rng, userRng, zipfSampler } from '../lib/random.js';

export const options = { vus: 1, iterations: 1 };

function assert(condition, message) {
  if (!condition) {
    throw new Error(`selftest 실패: ${message}`);
  }
}

export function runSelfTest() {
  // 같은 초깃값이면 같은 수열, 다른 초깃값이면 다른 수열.
  const a = rng(42);
  const b = rng(42);
  const c = rng(43);
  let sameAsOther = 0;
  for (let i = 0; i < 1000; i++) {
    const x = a();
    assert(x >= 0 && x < 1, `난수가 [0, 1) 밖이다: ${x}`);
    assert(x === b(), `같은 초깃값의 ${i}번째 값이 다르다`);
    if (x === c()) sameAsOther++;
  }
  assert(sameAsOther < 10, '초깃값이 달라도 수열이 같다');

  // 사용자별·용도별 난수는 서로 독립이고, 다시 만들면 같다.
  assert(userRng(42, 7, 1)() !== userRng(42, 7, 2)(), '용도(salt)가 달라도 첫 값이 같다');
  assert(userRng(42, 7, 1)() !== userRng(42, 8, 1)(), '사용자가 달라도 첫 값이 같다');
  assert(userRng(42, 7, 1)() === userRng(42, 7, 1)(), '같은 사용자·용도인데 첫 값이 다르다');

  // 인기 쏠림(Zipf, 지수 1.0, 50개): 1위 약 22.2%, 상위 5개 약 50.8%.
  const n = 100000;
  const sample = zipfSampler(50, 1.0);
  const rand = rng(7);
  const counts = new Array(50).fill(0);
  for (let i = 0; i < n; i++) {
    const k = sample(rand);
    assert(Number.isInteger(k) && k >= 0 && k < 50, `순위가 0..49 밖이다: ${k}`);
    counts[k]++;
  }
  const top1 = counts[0] / n;
  const top5 = counts.slice(0, 5).reduce((s, v) => s + v, 0) / n;
  assert(top1 > 0.21 && top1 < 0.24, `1위 비율이 기대(약 0.222)와 다르다: ${top1}`);
  assert(top5 > 0.48 && top5 < 0.54, `상위 5개 비율이 기대(약 0.508)와 다르다: ${top5}`);

  // 서로 다른 희망 반 뽑기.
  for (let i = 0; i < 1000; i++) {
    const picks = pickDistinct(sample, rand, 3);
    assert(picks.length === 3 && new Set(picks).size === 3, `서로 다른 3개가 아니다: ${picks}`);
  }

  // 도착 모델: 70%가 첫 1초, 나머지가 이후 10초.
  let firstSecond = 0;
  let maxDelay = 0;
  for (let i = 0; i < n; i++) {
    const d = arrivalDelayMs(rand());
    if (d < 1000) firstSecond++;
    if (d > maxDelay) maxDelay = d;
  }
  const ratio = firstSecond / n;
  assert(ratio > 0.69 && ratio < 0.71, `첫 1초 도착 비율이 0.7이 아니다: ${ratio}`);
  assert(maxDelay < 11000, `도착 지연이 11초를 넘는다: ${maxDelay}`);

  // 일정한 속도로 요청을 내는 흐름의 가상 사용자 수: 요청 하나가 시간 제한까지 걸려도 모자라지 않게.
  assert(vusFor(300, 10000) === 3300, `vusFor(300, 10000) = ${vusFor(300, 10000)}`);
  assert(vusFor(50, 10000) === 550, `vusFor(50, 10000) = ${vusFor(50, 10000)}`);
  assert(vusFor(1, 100) === 1, `vusFor(1, 100) = ${vusFor(1, 100)}`);

  // 로그인 시점: 구간 안에 있고, 같은 사용자는 같은 시점이며, 사용자마다 흩어져 있다.
  const windowMs = 20000;
  const seen = new Set();
  for (let i = 0; i < 1000; i++) {
    const at = loginAtMs(42, i, windowMs);
    assert(at >= 0 && at < windowMs, `로그인 시점이 구간 밖이다: ${at}`);
    assert(at === loginAtMs(42, i, windowMs), '같은 사용자의 로그인 시점이 다르다');
    seen.add(Math.floor(at / 1000));
  }
  assert(seen.size === 20, `로그인 시점이 구간에 고르게 퍼지지 않았다: ${seen.size}초에만 있다`);
}

export function setup() {
  runSelfTest();
  console.log('selftest 통과');
}

export default function () {}
