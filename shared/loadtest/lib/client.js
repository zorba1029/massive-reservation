// 예약 API 호출과 응답 기록. 부하 시나리오가 함께 쓴다.
// phase 1의 API 경로와 응답 형식에 맞춰져 있다. 다른 phase에서 API가 달라지면 이 파일을 그 phase용으로 나눈다.
import http from 'k6/http';

// 4xx는 업무상 거절(매진, 중복 등)이므로 실패로 세지 않는다. 실패는 5xx와 응답 없음이다.
http.setResponseCallback(http.expectedStatuses({ min: 200, max: 499 }));

// k6의 오류 코드: 요청 시간 초과.
const K6_REQUEST_TIMEOUT = 1050;

const JSON_HEADER = { 'Content-Type': 'application/json' };

// 응답에서 결과 코드를 읽는다. 응답을 받지 못했으면 TIMEOUT 또는 NETWORK,
// 본문이 약속한 형식이 아니면 HTTP_<상태>를 돌려준다.
export function codeOf(res) {
  if (res.status === 0) {
    return res.error_code === K6_REQUEST_TIMEOUT ? 'TIMEOUT' : 'NETWORK';
  }
  try {
    const code = res.json('code');
    if (typeof code === 'string' && code.length > 0) return code;
  } catch (_) {
    // JSON이 아닌 본문
  }
  return `HTTP_${res.status}`;
}

// 결과를 알 수 없는 응답인가. 같은 키로 다시 보내 결과를 확인해야 한다.
export function isUncertain(res, code) {
  if (code === 'BUSY') return false;
  return res.status === 0 || res.status >= 500;
}

// 응답 기록 한 줄. 검증 도구가 이 기록을 DB와 대조한다.
// k6를 --log-format raw --console-output <파일>로 실행하면 console.log의 내용이 그대로 한 줄씩 파일에 남는다
// (k6 2.4.0에서 확인). 검증 도구는 {"evt" 로 시작하는 줄만 읽으므로 evt를 맨 앞에 둔다.
export function record(evt, user, classId, idemKey, res, code, seq, sentAtMs) {
  const event = {
    evt,
    user_id: user.id,
    class_id: classId,
    idem_key: idemKey,
    code,
    status: res.status,
    seq,
    t_ms: Math.round(sentAtMs),
    dur_ms: Math.round(res.timings.duration),
  };
  if (code === 'CONFIRMED') {
    try {
      event.reservation_id = res.json('reservation_id');
    } catch (_) {
      // 없으면 적지 않는다
    }
  }
  console.log(JSON.stringify(event));
}

// 실행 정보 한 줄. 보고서가 읽는다(검증 도구는 건너뛴다).
export function recordMeta(meta) {
  console.log(JSON.stringify({ meta }));
}

// timeoutMs: 예약·취소 요청의 시간 제한. quickTimeoutMs: 조회와 평소 트래픽의 시간 제한.
// 조회와 평소 트래픽은 일정한 속도로 계속 나가므로, 시간 제한이 길면 그만큼 많은 가상 사용자가 필요하다.
export function api(baseUrl, timeoutMs, quickTimeoutMs) {
  const timeout = `${timeoutMs}ms`;
  const quickTimeout = `${quickTimeoutMs || timeoutMs}ms`;

  // extra.tags: 요청에 붙일 태그(구간 period, 폭주하는 단지인지 hot 등).
  // extra.keepBody: 조회지만 본문을 읽어야 할 때(빈자리를 찾는 사용자).
  function opts(kind, token, extra) {
    const headers = { 'X-Traffic-Kind': kind };
    if (token) headers.Authorization = `Bearer ${token}`;
    const tags = Object.assign({ traffic: kind }, (extra && extra.tags) || {});
    if (extra && extra.idemKey) headers['Idempotency-Key'] = extra.idemKey;
    if (extra && extra.json) Object.assign(headers, JSON_HEADER);
    const quick = kind === 'background' || kind === 'browse';
    if (!quick) return { headers, tags, timeout };
    if (extra && extra.keepBody) return { headers, tags, timeout: quickTimeout };
    // 조회와 평소 트래픽은 본문을 읽지 않는다. 본문을 버려 부하 발생기의 메모리와 CPU를 아낀다
    // (응답 시간과 상태 코드는 그대로 잰다).
    return { headers, tags, timeout: quickTimeout, responseType: 'none' };
  }

  return {
    // 로그인 요청 하나를 http.batch에 넣을 수 있는 모양으로 만든다.
    loginRequest(login, password) {
      return {
        method: 'POST',
        url: `${baseUrl}/api/v1/auth/login`,
        body: JSON.stringify({ login, password }),
        params: { headers: JSON_HEADER, tags: { traffic: 'setup' }, timeout: '120s' },
      };
    },
    // 가상 사용자가 자기 계정으로 로그인한다. 부하 구분은 login이다(서버 지표에서는 other로 묶인다).
    login(login, password, tags) {
      return http.post(`${baseUrl}/api/v1/auth/login`, JSON.stringify({ login, password }), {
        headers: JSON_HEADER,
        tags: Object.assign({ traffic: 'login' }, tags || {}),
        timeout,
      });
    },
    currentRound(token) {
      return http.get(`${baseUrl}/api/v1/rounds/current`, opts('setup', token));
    },
    setSchedule(token, roundId, openAtMs, closeAtMs) {
      return http.put(
        `${baseUrl}/api/v1/admin/rounds/${roundId}/schedule`,
        JSON.stringify({ open_at_ms: openAtMs, close_at_ms: closeAtMs }),
        opts('setup', token, { json: true }),
      );
    },
    classes(token, roundId, kind, tags) {
      return http.get(`${baseUrl}/api/v1/rounds/${roundId}/classes`, opts(kind, token, { tags }));
    },
    availability(token, roundId, kind, tags, keepBody) {
      return http.get(`${baseUrl}/api/v1/rounds/${roundId}/availability`, opts(kind, token, { tags, keepBody }));
    },
    reserveUrl(roundId, classId) {
      return `${baseUrl}/api/v1/rounds/${roundId}/classes/${classId}/reservations`;
    },
    reserveParams(token, idemKey) {
      return opts('reserve', token, { idemKey });
    },
    reserve(token, roundId, classId, idemKey) {
      return http.post(this.reserveUrl(roundId, classId), null, this.reserveParams(token, idemKey));
    },
    cancel(token, reservationId, idemKey) {
      return http.del(`${baseUrl}/api/v1/reservations/${reservationId}`, null, opts('reserve', token, { idemKey }));
    },
    notices(token, tags) {
      return http.get(`${baseUrl}/api/v1/bg/notices`, opts('background', token, { tags }));
    },
    me(token, tags) {
      return http.get(`${baseUrl}/api/v1/bg/me`, opts('background', token, { tags }));
    },
    visit(token, tags) {
      return http.post(`${baseUrl}/api/v1/bg/visits`, null, opts('background', token, { tags }));
    },
  };
}
