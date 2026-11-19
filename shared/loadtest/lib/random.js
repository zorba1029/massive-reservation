// 초깃값이 있는 난수와 인기 쏠림 추출. 같은 초깃값이면 같은 부하가 만들어지게 한다.
// Math.random()은 실행마다 달라지므로 부하 모델에서는 쓰지 않는다.

// 초깃값으로 만든 난수 함수. 호출할 때마다 [0, 1)의 값을 돌려준다 (mulberry32).
export function rng(seed) {
  let state = seed >>> 0;
  return function () {
    state = (state + 0x6d2b79f5) >>> 0;
    let t = state;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

// 32비트 정수를 고르게 섞는다. 이웃한 초깃값(사용자 순번 등)이 비슷한 수열을 만들지 않게 한다.
function mix(x) {
  let h = x >>> 0;
  h = Math.imul(h ^ (h >>> 16), 0x85ebca6b);
  h = Math.imul(h ^ (h >>> 13), 0xc2b2ae35);
  return (h ^ (h >>> 16)) >>> 0;
}

// 사용자별로 독립된 난수 함수. salt는 용도를 구분하는 정수다(도착 시각 1, 희망 반 2, 행동 3).
export function userRng(seed, userIndex, salt) {
  const a = mix((seed >>> 0) + 0x9e3779b9);
  const b = mix(a ^ ((userIndex + 1) >>> 0));
  return rng(mix(b ^ Math.imul(salt + 1, 0x27d4eb2f)));
}

// 인기 쏠림(Zipf) 추출기. 순위 k(0부터)의 가중치는 1 / (k+1)^exponent 이다.
// 돌려주는 함수는 난수 함수를 받아 0..n-1의 순위를 고른다.
export function zipfSampler(n, exponent) {
  const cumulative = new Array(n);
  let total = 0;
  for (let k = 0; k < n; k++) {
    total += 1 / Math.pow(k + 1, exponent);
    cumulative[k] = total;
  }
  return function (rand) {
    const target = rand() * total;
    let lo = 0;
    let hi = n - 1;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (cumulative[mid] > target) {
        hi = mid;
      } else {
        lo = mid + 1;
      }
    }
    return lo;
  };
}

// 서로 다른 순위 count개를 뽑는다. 이미 뽑은 것이 나오면 다시 뽑는다.
export function pickDistinct(sampler, rand, count) {
  const picked = [];
  while (picked.length < count) {
    const k = sampler(rand);
    if (!picked.includes(k)) {
      picked.push(k);
    }
  }
  return picked;
}
