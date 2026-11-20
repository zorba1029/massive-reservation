# Phase 1 Part D — 현재 시스템을 닮은 기준선(L0)과 장애 재현 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 현재 운영 시스템에서 흔할 법한 처리 방식(L0)을 설정으로 켜고 끌 수 있게 만들고, 1,500명에서 장애가 재현되는지, 어느 항목이 원인인지를 측정으로 가린다.

**Architecture:** 판정기에 두 번째 방식(`legacy`: 세고 나서 넣는다)을 추가하고, 단지서버를 흉내 낸 지연, 반마다 따로 세는 잔여석 조회, 긴 연결 대기를 각각 환경 변수로 켠다. 기본값은 모두 지금의 L1이다. 서버는 자기가 실제로 어떤 설정으로 떠 있는지를 지표로 내보내고, 보고서는 그 값을 적는다. 측정은 L1에 L0 항목을 하나씩 얹은 것과 전부 켠 것을 같은 부하로 비교한다.

**Tech Stack:** Rust(axum, sqlx, tokio), MySQL 8.4, Prometheus, k6, bash + jq, Docker Compose, GNU Make.

**Spec:** [phase1/notes/PLAN.md](../PLAN.md) 5장(실험 구성과 L0의 내용), 7장(측정과 실험표), 8장(통과 기준 1), 12장(넘긴 항목). [PLAN.md](../../../PLAN.md) 2장(불변 조건), 9장(측정 규칙). 작업 지침은 [CLAUDE.md](../../../CLAUDE.md). 앞선 결과는 [reports/l1-1500.md](../reports/l1-1500.md).

## 이 Part의 결론이 말할 수 있는 것과 없는 것

L0의 항목은 모두 **[가정]**이다. 운영 시스템을 직접 본 것이 아니다. 그래서:

- L0에서 장애가 재현되면 "이런 구조라면 1,500명에서 이렇게 무너진다"까지 말할 수 있다. "운영 장애의 원인이 이것이다"는 말할 수 없다. 그 말은 운영 쪽 확인(장애 때 어디가 먼저 느려졌는지, 단지서버를 DB 연결을 쥔 채 호출하는지, 연결 풀 크기)이 있어야 한다.
- 장애가 나오도록 항목을 고른 면이 있다. 그래서 전부 켠 결과만 보지 않고, 항목을 하나씩 얹어 **어느 항목이 얼마만큼** 나빠지게 하는지를 본다. 이것이 Part D의 실제 산출물이다.
- 재현되지 않으면 L0의 가정이 틀린 것이다. 그때는 멈추고 사용자에게 알린다. 재현하지 못한 채 다음 Part의 개선 효과를 주장하지 않는다.

## 확인을 받는 지점 (CLAUDE.md "작업 방식")

계획의 승인은 아래 작업들의 승인이 아니다. **실행 직전에 따로 확인받는다.**

| 지점 | 무엇을 확인받는가 |
|---|---|
| 각 Task의 마지막 "커밋" 단계 | 변경 파일 목록과 커밋 메시지. 사용자가 직접 커밋해도 된다 |
| Task 2, 5의 시험 실행 | `make measure`가 가상 데이터를 지우고 다시 만든다 |
| Task 6의 측정 전체 | 실행 목록, 번마다 초기화한다는 것, 예상 시간 |

`git push`는 하지 않는다. `make -n`을 `measure`, `smoke`, `e2e`에 쓰지 않는다.

## Global Constraints

- 전부 Docker 안에서 실행한다. 호스트에는 Docker, make, git만 필요하다.
- **기본값은 L1이다.** 새 환경 변수를 하나도 주지 않으면 동작이 Part C와 같아야 한다. 기존 테스트 164개가 그대로 통과한다.
- **한 번에 하나만 바꾼다.** L0의 항목은 각각 따로 켜고 끌 수 있어야 한다.
- **L0은 일부러 나쁘게 만든 경로다. 고치지 않는다.** 다만 불변 조건 1~2(정원, 중복, 상한, 시간 겹침)는 L0에서도 지켜야 한다. 정원 초과를 내는 기준선은 비교 대상이 될 수 없다.
- **DB의 최종 방어선은 그대로 둔다**: 정원 CHECK, (반, 사용자) 유일, 상한 CHECK, 시간 칸 유일, 멱등 키 유일. `legacy` 판정도 이 제약들을 건드리지 않는다.
- 잘못된 설정값은 기본값으로 넘어가지 않고 **서버 시작을 실패**시킨다. 오타 하나로 L1을 L0이라고 재는 일이 없어야 한다.
- 보고서에는 Makefile이 넘긴 값이 아니라 **서버가 실제로 쓰고 있는 설정**을 적는다.
- 판정 코드를 고치면 동시 실행 테스트를 20회 반복한다: `make shell`에서 `cargo test -p api --test judge_concurrency -- --test-threads=1`.
- 요청 처리 경로에서 `unwrap`/`expect` 금지. `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` 통과. 쿼리를 바꾸면 `make sqlx-prepare`.
- 측정: 각 구성은 3회 재고 중앙값과 범위를 적는다. p99의 두세 배 차이는 구성의 차이로 읽지 않는다(Part C의 관찰). 정합성이 깨진 실행의 수치는 무효다.
- 주석·문서는 한국어, 식별자는 영어. 최상위 단계는 phase, 부하의 시간 구간은 period라고 부른다.

## Review Focus

1. **`legacy` 판정이 동시 요청에서 정원을 넘긴다** — 마지막 한 자리에 여러 요청이 동시에 들어와도 확정 수가 정원을 넘지 않는다. 교착으로 되돌려진 요청은 재시도하거나 `BUSY`로 끝난다. (Task 3)
2. **잘못된 설정값이 조용히 기본값이 된다** — `JUDGE=legcy` 같은 값은 시작을 실패시킨다. 보고서는 서버가 내보낸 설정을 적는다. (Task 1, 5)
3. **지연 중에 클라이언트가 먼저 포기한다** — 단지서버 지연이 요청 시간 제한보다 길면 클라이언트는 `TIMEOUT`을 받지만 서버는 뒤에 커밋한다. 같은 키로 다시 보내면 그 확정을 돌려받고, 검증 도구는 이 쌍을 위반으로 세지 않는다. (Task 4)
4. **무너지는 서버 앞에서 부하 발생기가 부하를 줄인다** — 응답이 느려져도 조회·평소 트래픽이 정해진 속도로 계속 나간다. 누락이 생기면 무효다. (Task 2)
5. **잔여석 조회 방식을 바꿨더니 값이 달라진다** — 반마다 세는 방식과 묶음 조회가 같은 잔여석을 돌려준다. (Task 4)

## File Structure

```
phase1/backend/rust-axum/crates/api/
├── src/config.rs              # (수정) 새 설정 5개와 검증
├── src/metrics.rs             # (수정) 지표 미리 만들기, 설정 지표, 풀 사용량, 트랜잭션 시간, 재시도 수
├── src/routes.rs              # (수정) 풀 사용량 갱신, 지표 미리 만들기 호출
├── src/main.rs                # (수정) 연결 대기 시간 설정
├── src/lib.rs                 # (수정) 판정기에 방식과 지연 설정 전달
├── src/judge/mod.rs           # (수정) JudgeMode, Upstream, 방식에 따라 나눠 부르기
├── src/judge/legacy.rs        # 세고 나서 넣는 판정
├── src/judge/reserve.rs       # (수정) 커밋 전후의 지연 지점
├── src/handlers/catalog.rs    # (수정) 반마다 세는 잔여석 조회
├── tests/judge_legacy.rs      # legacy 판정의 결과 종류
├── tests/judge_concurrency.rs # (수정) 두 방식 모두에 대해 실행
├── tests/http_catalog.rs      # (수정) 조회 방식 비교
└── tests/http.rs              # (수정) 설정 지표, 미리 만든 지표
phase1/docker-compose.yml      # (수정) 새 환경 변수 전달
phase1/Makefile                # (수정) CONFIG=L0 묶음
shared/loadtest/scenarios/rush.js    # (수정) 가상 사용자 수 산정
shared/scripts/server-metrics.sh     # (수정) 설정, 풀 사용량, 트랜잭션 시간, 재시도 수
shared/scripts/measure-report.sh     # (수정) 서버 설정 절, 넘긴 항목 두 가지
phase1/notes/reports/           # l0-* 보고서와 관찰
```

---

### Task 1: 설정과 서버 지표 보강

L0의 원인을 서버 지표로 가리려면, 지표가 폭주의 첫 순간을 놓치지 않아야 하고(Part C에서 넘긴 항목), 서버가 어떤 설정으로 떠 있는지 밖에서 볼 수 있어야 한다. 이 Task는 설정값을 읽기만 한다. 동작은 Task 3, 4에서 바뀐다.

**Files:**
- Modify: `api/src/config.rs`, `api/src/metrics.rs`, `api/src/routes.rs`, `api/src/main.rs`, `api/tests/http.rs`, `api/tests/common/mod.rs`, `phase1/docker-compose.yml`

**Interfaces:**
- Produces:
  - 환경 변수와 `AppConfig` 필드:

    | 환경 변수 | 필드 | 값 | 기본값 |
    |---|---|---|---|
    | `JUDGE` | `judge_mode: JudgeMode` | `atomic`, `legacy` | `atomic` |
    | `UPSTREAM_DELAY_MS` | `upstream_delay_ms: u64` | 0 이상 | `0` |
    | `UPSTREAM_IN_TX` | `upstream_in_tx: bool` | `on`, `off` | `off` |
    | `AVAILABILITY` | `availability_mode: AvailabilityMode` | `counter`, `per_class` | `counter` |
    | `DB_ACQUIRE_TIMEOUT_MS` | `db_acquire_timeout_ms: u64` | 1 이상 | `3000` |

  - `pub enum JudgeMode { Atomic, Legacy }`, `pub enum AvailabilityMode { Counter, PerClass }` — `config.rs`에 두고 `as_str()`을 제공한다.
  - 그 밖의 값은 `ConfigError::Invalid { name, value }`.
  - 지표:
    - `app_config_info{judge, upstream_delay_ms, upstream_in_tx, availability, db_max_connections, db_acquire_timeout_ms} 1` — 시작할 때 한 번 정한다.
    - `db_pool_connections{pool, state}` (`state`: `in_use`, `idle`) — `/metrics`를 그릴 때 `pool.size()`와 `pool.num_idle()`로 채운다.
    - `judge_tx_duration_seconds{op}` — 판정 트랜잭션이 연결을 쥔 시간(시작부터 커밋·롤백까지). 구간은 응답 시간과 같은 것에 5, 10, 30을 더한다.
    - `judge_retries_total{op, reason}` (`reason`: `deadlock`, `lock_wait`, `idem`).
  - `Metrics::preregister(&self, routes: &[(&str, &str)])` — 알려진 (메서드, 경로) × 부하 구분 4개에 대해 응답 시간 지표를, 알려진 (작업, 결과)에 대해 판정 결과 지표를 0으로 미리 만든다. `build_router`가 부른다.
  - `Metrics::observe_judge_tx(&self, op: &str, elapsed: Duration)`, `Metrics::count_judge_retry(&self, op: &str, reason: &str)` — Task 3이 쓴다.
  - `docker-compose.yml`의 `api` 서비스가 위 5개 변수를 `${이름:-기본값}` 형태로 넘긴다.

- [ ] **Step 1: 실패하는 테스트 작성**
  - `config.rs`의 단위 테스트:
    - `defaults_are_l1`: 변수를 주지 않으면 `Atomic`, `0`, `false`, `Counter`, `3000`.
    - `reads_l0_settings`: `JUDGE=legacy`, `UPSTREAM_DELAY_MS=200`, `UPSTREAM_IN_TX=on`, `AVAILABILITY=per_class`, `DB_ACQUIRE_TIMEOUT_MS=30000`을 그대로 읽는다.
    - `rejects_unknown_values`: `JUDGE=legcy`, `UPSTREAM_IN_TX=yes`, `AVAILABILITY=bundle`, `UPSTREAM_DELAY_MS=-1`, `DB_ACQUIRE_TIMEOUT_MS=0` 각각이 `ConfigError::Invalid`이고 `name`이 그 변수 이름이다.
  - `tests/http.rs`:
    - `metrics_expose_running_config`: `/metrics`에 `app_config_info{`로 시작하고 `judge="atomic"`과 `availability="counter"`가 든 줄이 있다.
    - `request_series_exist_before_the_first_request`: 아무 요청도 보내지 않고 `/metrics`를 읽으면 `http_request_duration_seconds_count{method="POST",route="/api/v1/rounds/{round_id}/classes/{class_id}/reservations",traffic="reserve"} 0`과 `reservation_outcomes_total{op="reserve",outcome="CONFIRMED"} 0`이 있다.
    - `metrics_expose_pool_usage`: `/healthz`를 한 번 부른 뒤 `db_pool_connections{pool="default",state="idle"}`의 값이 1 이상이다.
- [ ] **Step 2: 실패 확인.** Run: `make shell`에서 `cargo test -p api --lib config && cargo test -p api --test http` — Expected: 새 테스트 6개 FAIL(컴파일 실패 포함).
- [ ] **Step 3: 구현.** `on`/`off` 해석은 한 함수로 둔다. 연결 대기 시간은 `main.rs`의 상수 대신 설정값을 쓴다.
- [ ] **Step 4: 통과 확인.** Run: `make lint && make test` — Expected: 전체 통과, 기존 164개에 새 테스트가 더해진다.
- [ ] **Step 5: 시작 실패 확인.** Run: `JUDGE=legcy make api; make api-logs | tail -3; make api-stop` — Expected: API가 준비 상태가 되지 못하고, 로그에 `환경 변수 JUDGE의 값이 잘못됐다: legcy`가 있다.
- [ ] **Step 6: 커밋 (사용자 확인 후)** — `feat(api): L0 설정을 읽고, 실행 설정·풀 사용량·판정 시간을 지표로 내보낸다`

### Task 2: 무너지는 서버 앞에서도 부하를 유지하는 부하 발생기

지금은 조회·평소 트래픽 흐름이 가상 사용자를 1초 치만 미리 만든다. 응답이 초 단위로 느려지면 가상 사용자가 모자라 요청이 누락되고, 그 실행은 무효가 된다. L0은 일부러 느린 서버이므로 먼저 고친다.

**Files:**
- Modify: `shared/loadtest/scenarios/rush.js`, `shared/scripts/measure-report.sh`

**Interfaces:**
- Produces:
  - 일정 속도 흐름의 가상 사용자 수: `ceil(초당 요청 수 × REQUEST_TIMEOUT_MS / 1000) + 여유 10%`. 미리 만드는 수와 최대 수를 같게 한다(실행 중에 새로 만들지 않는다). 기본값이면 조회 3,300개, 평소 트래픽 550개다.
  - 모든 요청은 `REQUEST_TIMEOUT_MS` 안에 끝나므로, 이 수면 서버가 아무리 느려도 누락이 생기지 않는다. 누락이 생기면 부하 발생기 쪽 문제이고 무효다(기준 유지).
  - 보고서의 부하 발생기 절에 "가상 사용자 최대 사용 수"(`vus_max`)를 적는다.
  - 보고서의 넘긴 항목 두 가지: "확정을 얻은 사용자 비율"을 "확정을 얻은 사용자 비율(취소 전)"으로, 값이 없는 지표는 요약 표에서 0이 아니라 "없음"으로.

- [ ] **Step 1: 자체 검사 추가.** `selftest.js`에 가상 사용자 수 산정 함수(`vusFor(rate, timeoutMs)`)의 검사를 넣는다: `vusFor(300, 10000) === 3300`, `vusFor(50, 10000) === 550`, `vusFor(1, 100) === 1`. 함수는 `lib/arrival.js`에 둔다. Run: `make loadtest-selftest` — Expected: 함수가 없어 실패.
- [ ] **Step 2: 구현.** Run: `make loadtest-selftest` — Expected: `selftest 통과`.
- [ ] **Step 3: 부하 발생기가 이 수를 감당하는지 확인 (사용자 확인 후 — 가상 데이터를 다시 만든다).** Run: `make measure NAME=d-vus-check` — Expected: "유효, 정합성 통과", 누락 0건, 전송 지연 p99가 Part C(약 4ms)의 두 배 안. 벗어나면 가상 사용자가 로그인 토큰 전체를 한 벌씩 갖는 것이 원인인지 확인하고(k6 컨테이너의 메모리), 줄이는 방법을 사용자에게 제안한 뒤 멈춘다.
- [ ] **Step 4: L1의 수치가 Part C와 같은 범위인지 확인.** 같은 보고서에서 자리를 잡은 사용자의 대기 중간값이 4~6ms, 평소 트래픽 폭주 구간 p99가 3~6ms 안인지 본다. 벗어나면 부하 발생기가 서버의 자원을 빼앗고 있는 것이므로 기록하고 사용자에게 알린다.
- [ ] **Step 5: 커밋 (사용자 확인 후)** — `feat(loadtest): 응답이 느려져도 부하를 유지하도록 가상 사용자 수를 정한다`

### Task 3: 세고 나서 넣는 판정 (`JUDGE=legacy`)

**Files:**
- Create: `api/src/judge/legacy.rs`, `api/tests/judge_legacy.rs`
- Modify: `api/src/judge/mod.rs`, `api/src/lib.rs`, `api/tests/judge_concurrency.rs`, `api/tests/common/mod.rs`

**Interfaces:**
- Consumes: Task 1의 `JudgeMode`, `Metrics::observe_judge_tx`, `Metrics::count_judge_retry`.
- Produces:
  - `Judge::with_mode(self, mode: JudgeMode) -> Self`. `Judge::reserve`가 방식에 따라 `reserve::attempt` 또는 `legacy::attempt`를 부른다. 재시도와 `BUSY` 처리는 두 방식이 함께 쓴다.
  - 취소는 방식과 무관하게 지금의 `cancel::attempt`를 쓴다(장애가 나는 경로가 아니다).
  - `legacy::attempt(judge: &Judge, input: &ReserveInput) -> Result<ReserveResult, Stop>` — 한 트랜잭션에서 아래 순서로 한다. "읽고 → 판단하고 → 쓴다"가 요점이다.

    | 순서 | SQL | 판정 |
    |---|---|---|
    | 1 | 멱등 키 조회 (`atomic`과 같은 쿼리) | 같은 요청의 확정이 현재 상태면 그 결과, 다른 요청이면 `IDEMPOTENCY_KEY_REUSED` |
    | 2 | 반과 회차 조회 (`atomic`과 같은 쿼리, 정원 포함) | 없음 404, 다른 단지 403, `NOT_OPEN`, `CLOSED` |
    | 3 | `SELECT COUNT(*) FROM reservations WHERE class_id = ? AND status = 'CONFIRMED' FOR UPDATE` | 정원 이상이면 `SOLD_OUT` |
    | 4 | `SELECT id, status FROM reservations WHERE class_id = ? AND user_id = ? FOR UPDATE` | 확정이면 `DUPLICATE` |
    | 5 | `SELECT COUNT(*) FROM reservations WHERE round_id = ? AND user_id = ? AND status = 'CONFIRMED' FOR UPDATE` | 상한 이상이면 `LIMIT_EXCEEDED` |
    | 6 | 내 확정 반들의 시간 칸과 이 반의 시간 칸이 겹치는지 조회 (`reservations` ⋈ `class_slots`) | 겹치면 `TIME_CONFLICT` |
    | 7 | 예약 행 INSERT(취소된 행이 있으면 UPDATE), `classes.reserved + 1`, `user_round_quota` 갱신, `user_slots` INSERT, 이벤트 INSERT | DB 제약에 걸리면 해당 거절로 바꾼다(아래) |
    | 8 | 커밋 | 실패하면 `UNKNOWN` |

  - 7번에서 DB의 최종 방어선에 걸린 경우: 정원 CHECK → `SOLD_OUT`, (반, 사용자) 유일 → `DUPLICATE`, 상한 CHECK → `LIMIT_EXCEEDED`, 시간 칸 유일 → `TIME_CONFLICT`, 멱등 키 유일 → 되돌리고 재시도. 판정에 들어간 뒤의 거절은 `atomic`과 같이 같은 키의 확정을 다시 확인한다.
  - 교착(1213)과 잠금 대기 시간 초과(1205)는 되돌리고 `Stop::Retry`. 이때 `count_judge_retry`를 부른다. `atomic`의 재시도에도 같은 계수를 넣는다.
  - 두 방식 모두 트랜잭션이 끝날 때 `observe_judge_tx`를 부른다.
  - 테스트 도우미 `common::judge(pool, mode: JudgeMode) -> Judge`.

- [ ] **Step 1: 실패하는 테스트 작성**
  - `tests/judge_legacy.rs` — `judge_reserve.rs`의 결과 종류 테스트를 `Legacy`로 다시 돈다. 테스트 이름과 단언:
    - `confirms_and_updates_all_counters`: 확정 뒤 `classes.reserved = 1`, `user_round_quota.reserved_count = 1`, `user_slots`가 그 반의 칸 수만큼, 이벤트 1건, 검증 도구 위반 0건.
    - `sold_out_when_full`, `duplicate_for_the_same_class`, `limit_exceeded_at_the_fourth_class`, `time_conflict_for_overlapping_classes`, `not_open_before_open_time`, `closed_after_close_time` — 각각 해당 거절이고 DB에 남는 것이 없다.
    - `same_key_replays_the_confirmation`, `same_key_for_another_class_is_reused_error`
    - `reserve_again_after_cancel_reuses_the_row`: 취소 뒤 다시 예약하면 `reservations`의 행 수가 그대로 1이다.
  - `tests/judge_concurrency.rs` — 기존 12개 테스트를 두 방식 모두로 돈다(방식을 인자로 받는 본문 함수 + 방식별 테스트 두 개). `Legacy`에서의 단언:
    - 마지막 한 자리에 30명: 확정 정확히 1건, 나머지는 `SOLD_OUT` 또는 `BUSY`, 검증 도구 위반 0건.
    - 빈 반(정원 2)에 30명: 확정 정확히 2건.
    - 한 사용자가 겹치는 반 두 개에 동시에: 확정 1건.
    - 한 사용자가 서로 다른 반 다섯 개에 동시에(상한 3): 확정 3건 이하.
    - 같은 키의 동시 요청 10개: 확정 1건이고 모든 응답이 `CONFIRMED` 또는 `BUSY`다.
  - `Legacy`에서는 교착이 흔하므로, "확정 + 매진 + `BUSY` = 요청 수"와 "확정 수 ≤ 정원"을 단언하고 `BUSY`의 수 자체는 단언하지 않는다.
- [ ] **Step 2: 실패 확인.** Run: `cargo test -p api --test judge_legacy --test judge_concurrency` — Expected: 컴파일 실패.
- [ ] **Step 3: 구현.** 3번의 `FOR UPDATE`는 일부러 넓게 잠근다(그 반의 확정 행 전체와 사이 구간). `atomic`의 잠금 순서 규칙은 `legacy`에 적용하지 않는다. 두 방식을 한 서버에서 섞어 쓰지 않으므로 서로 교착할 일은 없다.
- [ ] **Step 4: 통과 확인.** Run: `make sqlx-prepare && make lint && make test` — Expected: 전체 통과.
- [ ] **Step 5: 동시 실행 테스트 20회 반복.** Run: `make shell`에서 `for i in $(seq 20); do cargo test -p api --test judge_concurrency -- --test-threads=1 || break; done` — Expected: 20회 모두 통과. 한 번이라도 실패하면 그 실패가 정원 초과인지(구현 오류) 재시도 소진인지(단언이 너무 빡빡함)를 가려서 고친다.
- [ ] **Step 6: 커밋 (사용자 확인 후)** — `feat(judge): 세고 나서 넣는 판정(legacy)을 설정으로 추가`

### Task 4: 단지서버를 흉내 낸 지연과 반마다 세는 잔여석 조회

**Files:**
- Modify: `api/src/judge/mod.rs`, `api/src/judge/reserve.rs`, `api/src/judge/legacy.rs`, `api/src/lib.rs`, `api/src/handlers/catalog.rs`, `api/tests/judge_legacy.rs`, `api/tests/http_catalog.rs`, `api/tests/http_reservations.rs`

**Interfaces:**
- Consumes: Task 1의 설정, Task 3의 `legacy::attempt`.
- Produces:
  - `pub struct Upstream { pub delay: Duration, pub in_tx: bool }`, `Judge::with_upstream(self, upstream: Upstream) -> Self`.
  - 지연의 위치(두 판정 방식 모두): 지연이 0이면 아무 일도 하지 않는다. `in_tx`가 켜져 있으면 **기록을 모두 쓴 뒤 커밋 직전에** `tokio::time::sleep(delay)` — 트랜잭션과 연결과 행 잠금을 쥔 채로 기다린다. 꺼져 있으면 **커밋 뒤에** 기다린다(연결은 이미 돌려줬다). 거절과 재응답에는 지연이 없다.
  - 이것은 단지서버 연동이 아니다. "외부 응답을 기다리는 동안 DB 연결을 쥐는 구조"의 영향을 재는 장치이고, 지연만 있는 가짜다. `atomic`에 `UPSTREAM_IN_TX=on`을 주는 조합은 원인을 가리기 위한 실험용이며, L1의 규칙("트랜잭션 안에서 외부 호출을 하지 않는다")의 예외로 주석에 적는다.
  - `AVAILABILITY=per_class`일 때의 잔여석 조회: 응답 형식은 같고, 반마다 쿼리 한 번(`SELECT COUNT(*) FROM reservations WHERE class_id = ? AND status = 'CONFIRMED'`)으로 확정 수를 세어 `정원 − 확정 수`를 돌려준다. 한 요청이 연결 하나를 쥔 채 반의 수만큼 쿼리를 보낸다.

- [ ] **Step 1: 실패하는 테스트 작성**
  - `tests/judge_legacy.rs`(두 방식 모두로 돈다):
    - `in_tx_delay_holds_the_connection`: 풀 크기 1, 지연 300ms, `in_tx` 켬. 예약 하나를 시작하고 50ms 뒤 `pool.try_acquire()`가 `None`이다. 예약이 끝나면 `Some`이다.
    - `after_commit_delay_releases_the_connection`: 같은 조건에 `in_tx` 끔. 50ms 뒤 `pool.try_acquire()`가 `Some`이고, DB에는 이미 확정이 있다. 예약의 응답은 300ms가 지난 뒤에 온다.
    - `rejections_are_not_delayed`: 지연 500ms, 매진된 반에 대한 요청이 200ms 안에 `SOLD_OUT`으로 끝난다.
    - `caller_gives_up_but_the_confirmation_stands`: 지연 500ms, `in_tx` 켬. 호출을 100ms 시간 제한으로 감싸면 시간 초과가 난다. 1초 뒤 같은 키로 다시 부르면 `Confirmed { replayed: true }`이고, 확정 수는 1이다.
  - `tests/http_catalog.rs`:
    - `per_class_availability_matches_the_counter`: 예약 몇 건과 취소 한 건을 만든 뒤, 두 조회 방식으로 만든 앱의 `/availability` 응답에서 `classes` 배열이 같다.
  - `tests/http_reservations.rs`:
    - `uncertain_then_replayed_is_not_a_violation`: 위의 포기 뒤 재응답 흐름을 기록 파일로 만들어(`TIMEOUT` → 같은 키의 `CONFIRMED` 200) 검증 도구를 돌리면 위반 0건, `uncertain_pairs == 0`.
- [ ] **Step 2: 실패 확인.** Run: `cargo test -p api --test judge_legacy --test http_catalog --test http_reservations` — Expected: 새 테스트 FAIL.
- [ ] **Step 3: 구현.**
- [ ] **Step 4: 통과 확인.** Run: `make sqlx-prepare && make lint && make test` — Expected: 전체 통과. 이어서 Task 3 Step 5의 20회 반복을 다시 돈다.
- [ ] **Step 5: 커밋 (사용자 확인 후)** — `feat(api): 단지서버를 흉내 낸 지연과 반마다 세는 잔여석 조회를 설정으로 추가`

### Task 5: 구성 묶음과 보고서

**Files:**
- Modify: `phase1/Makefile`, `shared/scripts/server-metrics.sh`, `shared/scripts/measure-report.sh`, `shared/scripts/summary.sh`

**Interfaces:**
- Consumes: Task 1의 지표.
- Produces:
  - `make measure NAME=… CONFIG=<묶음>` — 묶음이 API의 환경 변수를 정한다. 개별 변수를 함께 주면 그 값이 이긴다.

    | `CONFIG` | `JUDGE` | `UPSTREAM_DELAY_MS` | `UPSTREAM_IN_TX` | `AVAILABILITY` | `DB_ACQUIRE_TIMEOUT_MS` |
    |---|---|---|---|---|---|
    | `L1` (기본) | `atomic` | `0` | `off` | `counter` | `3000` |
    | `L0` | `legacy` | `200` | `on` | `per_class` | `30000` |

    그 밖의 `CONFIG` 값은 오류로 끝난다. 보고서의 "구성" 칸은 `CONFIG` 값에, 개별로 바꾼 변수가 있으면 그것을 덧붙여 적는다(예: `L1 + JUDGE=legacy`).
  - `server.json`에 추가: `config`(서버의 `app_config_info` 라벨), `pool_in_use_max`(`max_over_time(db_pool_connections{state="in_use"}[구간])`), `judge_tx_p99_s`(작업별, 5초 창 p99의 최댓값), `judge_retries`(작업/이유별 누적값).
  - 보고서:
    - 실행 조건에 "서버가 쓰는 설정" 표(서버가 내보낸 값). Makefile이 넘긴 값과 다르면 **무효**(이유: "설정 불일치"). 비교를 위해 Makefile은 묶음을 푼 뒤의 다섯 값을 보고서 스크립트에 환경 변수로 넘긴다.
    - 서버 절에 풀 사용량 최댓값(전체 중 몇 개), 판정 트랜잭션이 연결을 쥔 시간의 p99, 재시도 수.
    - Task 1에서 지표를 미리 만들었으므로 "서버가 잰 응답 시간은 폭주의 첫 순간을 놓친다"는 설명을 지운다. 지우기 전에 Step 3에서 서버 쪽 건수와 사용자 쪽 건수가 맞는지 확인한다.
  - 요약 표의 지표에 추가: 예약 요청 중 시간 초과의 비율, `BUSY`의 비율, 풀 사용량 최댓값, 판정 트랜잭션 시간 p99, 재시도 수, 평소 트래픽 p99의 폭주 구간 ÷ 오픈 전.

- [ ] **Step 1: 스크립트와 Makefile 수정.**
- [ ] **Step 2: 판정 확인 (가짜 산출물, DB를 건드리지 않는다).** `RUN_DIR`에 준비한 파일로: (가) `server.json`의 `config.judge`가 `atomic`인데 `JUDGE=legacy`로 호출 → "무효(설정 불일치)". (나) `config`가 없는 `server.json` → "무효(서버 설정을 읽지 못함)". (다) 값이 맞음 → 유효. 임시 파일은 `phase1/out/` 아래에 만든다.
- [ ] **Step 3: 작은 규모로 두 묶음을 끝까지 (사용자 확인 후 — 가상 데이터를 다시 만든다).** 계정 200개짜리 가상 데이터(`scenarios/phase1_dev.toml`), `USERS=100 USERS_PER_COMPLEX=200 OPEN_IN_SEC=10 CANCEL_AFTER_SEC=15 REGRAB_SEC=10`으로 `CONFIG=L1`과 `CONFIG=L0`을 한 번씩. Expected:
  - 둘 다 정합성 위반 0건. L0 보고서의 설정 표가 `legacy`, `200`, `on`, `per_class`, `30000`이다.
  - L1에서 서버가 잰 예약 응답 건수(`http_request_duration_seconds_count`)가 사용자 쪽 예약 요청 수와 같다(첫 순간을 놓치지 않는다).
  - L0에서 판정 트랜잭션 시간 p99가 200ms 이상이다.
- [ ] **Step 4: 커밋 (사용자 확인 후)** — `feat: 구성 묶음(CONFIG=L0)과 서버 설정·풀 사용량 보고`

### Task 6: 측정 — L0과 원인 가리기

**Files:**
- Create: `phase1/notes/reports/l0-*.md`(실행별 보고서와 요약), `phase1/notes/reports/l0-1500.md`(관찰)

**Interfaces:**
- Consumes: Task 5의 `make measure CONFIG=…`, `make summary`.
- Produces: 측정 목록. 가상 데이터는 `scenarios/phase1_base.toml`(계정 3,500개, 750석), 접속자는 따로 적지 않으면 1,500명, 각 3회.

  | 이름 | 설정 | 보려는 것 |
  |---|---|---|
  | `l1-1500d` | `CONFIG=L1` | 이번 코드의 L1 기준(Part C와 같은 범위인지) |
  | `l0-1500` | `CONFIG=L0` | **장애 재현 (통과 기준 1)** |
  | `l1-legacy` | `L1` + `JUDGE=legacy` | 판정 방식만 바꿨을 때 |
  | `l1-intx200` | `L1` + `UPSTREAM_DELAY_MS=200 UPSTREAM_IN_TX=on` | 연결을 쥔 채 기다리는 것만 넣었을 때 |
  | `l1-aftertx200` | `L1` + `UPSTREAM_DELAY_MS=200` | 같은 지연을 연결을 돌려준 뒤에 기다릴 때 |
  | `l1-perclass` | `L1` + `AVAILABILITY=per_class` | 잔여석을 반마다 세는 것만 넣었을 때 |
  | `l0-delay0` | `L0` + `UPSTREAM_DELAY_MS=0` | L0에서 지연을 뺐을 때 |
  | `l0-delay1000` | `L0` + `UPSTREAM_DELAY_MS=1000` | 지연이 1초일 때 |
  | `l0-2500` | `CONFIG=L0`, `USERS=2500` | 실험표의 L0 2,500명 |

  9개 구성 × 3회 = 27번이다.

- [ ] **Step 1: 실행 전 확인 (사용자).** 위 목록, "27번이고 번마다 가상 데이터를 지우고 다시 만든다", 예상 시간(L1은 한 번에 약 2분. L0은 시간 초과를 기다리느라 더 걸릴 수 있다. `l0-1500` 한 번을 먼저 돌려 시간을 잰 뒤 나머지의 예상 시간을 알린다)을 보여 주고 확인받는다. 다른 프로젝트의 컨테이너를 내려 둘지도 묻는다.
- [ ] **Step 2: `l1-1500d` 3회와 `l0-1500` 3회.** Expected: `l1-1500d`가 Part C의 범위 안이다. `l0-1500`에 대해 통과 기준 1을 판정한다 — **예약 요청의 1% 이상이 시간 초과이거나, 평소 트래픽의 폭주 구간 p99가 오픈 전의 5배 이상**이면 재현이다(5배와 1%는 이 계획이 정한 문턱이다. PLAN은 "다발", "몇 배"라고만 적었다).
- [ ] **Step 3: 재현되지 않으면 멈춘다.** 수치와 함께 사용자에게 알리고, L0의 어느 가정을 바꿀지(지연의 크기, 연결 풀 크기, 서버 수)를 묻는다. 임의로 값을 올려 장애를 만들지 않는다.
- [ ] **Step 4: 무효인 실행의 처리.** 정합성 위반이 나오면 측정을 멈추고 원인을 찾는다(L0도 불변 조건 1~2를 지켜야 한다). 부하 발생기 쪽 무효(전송 지연, 누락)는 원인을 기록하고 그 구성을 다시 잰다.
- [ ] **Step 5: 나머지 7개 구성.** 구성마다 `make summary`로 요약을 만든다.
- [ ] **Step 6: 관찰 기록** (`l0-1500.md`). 숫자로 답할 것:
  - L0은 1,500명에서 어떻게 무너졌는가: 시간 초과와 `BUSY`의 비율, 자리를 잡은 사용자의 대기 시간, 오픈부터 750석이 다 팔릴 때까지 걸린 시간.
  - 평소 트래픽은 얼마나 나빠졌는가: 구간별 p99와 실패율.
  - 어디가 막혔는가: 풀 사용량(50개 중 몇 개), 연결 대기 시간, 판정 트랜잭션이 연결을 쥔 시간, 행 잠금 대기, 교착 재시도 수.
  - 어느 항목이 얼마만큼 나빠지게 하는가: 한 항목씩 얹은 네 구성을 L1과 나란히 놓은 표.
  - 같은 지연이라도 연결을 쥐고 기다릴 때와 돌려주고 기다릴 때의 차이.
  - 지연의 크기(0, 200, 1,000ms)에 따른 변화.
  - L0에서도 정합성이 지켜졌는가. 결과를 모르는 요청은 몇 건이고 최종 상태는 무엇이었는가.
  - 이 결과가 **말해 주지 않는 것**: L0의 항목은 가정이고, 장애가 나오도록 고른 면이 있다. 운영 쪽 확인으로 바꿔야 할 항목을 표로 적는다.
- [ ] **Step 7: 커밋 (사용자 확인 후)** — `docs(phase1): L0 1,500명 측정과 원인 가리기 보고서`

### Task 7: 마무리

**Files:**
- Modify: `CLAUDE.md`, `phase1/notes/PLAN.md`, `phase1/notes/plans/part-d-baseline-l0.md`

- [ ] **Step 1: CLAUDE.md 갱신.** "현재 상태"를 Part D 완료로. "명령"의 `make measure` 설명에 `CONFIG=L0`과 새 환경 변수를 넣는다. "실험 규칙"의 L0 항목이 지금 구현과 맞는지 확인한다.
- [ ] **Step 2: phase1/notes/PLAN.md 갱신.** 5장의 "L0의 내용" 표를 실제 구현에 맞춘다(잔여석 조회 항목, 연결 대기 시간의 설정 이름). 9장의 D를 완료로. 12장에서 처리한 항목(서버 지표의 첫 순간, 누락 규칙, 보고서 이름 두 가지)을 지우고 새로 넘기는 항목을 적는다.
- [ ] **Step 3: 이 문서 끝에 "계획에서 달라진 것" 표를 붙인다.**
- [ ] **Step 4: 전체 확인.** Run: `make lint && make test && make web-lint && make web-test && make loadtest-selftest` — Expected: 모두 통과.
- [ ] **Step 5: 커밋 (사용자 확인 후)** — `docs: phase 1 Part D 마무리`

---

## Part D 완료 기준

- 환경 변수만으로 L0과 L1, 그리고 L0의 항목을 하나씩 얹은 구성을 띄울 수 있다. 기본값은 L1이다.
- `legacy` 판정이 동시 요청에서도 불변 조건 1~2를 지킨다(동시 실행 테스트 20회 통과, 측정의 정합성 위반 0건).
- L0의 1,500명 측정에서 통과 기준 1을 판정했다. 재현됐으면 어느 항목이 얼마만큼 기여하는지의 표가 있고, 재현되지 않았으면 그 사실과 다음에 확인할 것이 보고서에 있다.
- 보고서가 서버의 실제 설정, 풀 사용량, 판정 트랜잭션 시간을 적는다.

## 계획을 쓰며 정한 것 (승인 전에 봐 주실 것)

| 항목 | 정한 내용 | 다른 선택 |
|---|---|---|
| 잔여석을 반마다 조회 | **서버가** 묶음 조회 한 번 안에서 반마다 쿼리를 보낸다 | PLAN 5장은 "화면이 반마다 호출"로 적었다. 그렇게 하면 조회 요청이 50배(초당 15,000건)가 되어, 재는 것이 DB가 아니라 요청 수 자체가 된다 |
| `legacy`의 멱등 키 | `atomic`과 같이 처리한다 | 실제 옛 시스템에는 멱등 키가 없을 가능성이 높다. 없애면 검증 도구의 요청 이력 대조와 겹쳐 누르기 실험을 L0에서 할 수 없다 |
| `legacy`의 취소 | 지금의 취소 판정을 그대로 쓴다 | 취소까지 옛 방식으로 만들 수 있지만 장애가 나는 경로가 아니다 |
| 지연의 위치 | 기록을 쓴 뒤 커밋 직전 | 좌석을 세기 전에 호출하는 구조도 있을 수 있다. 그 경우 행 잠금은 쥐지 않고 연결만 쥔다 |
| 재현의 문턱 | 시간 초과 1% 이상 또는 평소 트래픽 p99가 5배 이상 | PLAN은 "다발", "몇 배"로만 적었다 |
| 서버 수 | 1대, 풀 50개 그대로 | 운영은 수십 대라고 들었다. 서버 수와 풀 크기는 운영 확인이 있어야 정할 수 있어 이번에는 바꾸지 않는다 |
| 지연의 분포 | 고정값 | PLAN은 "분포 설정 가능"이라고 했다. 고정값으로 재현 여부를 먼저 보고, 필요하면 다음에 넣는다 |

## 이 계획에 없는 것

- 조회 캐시, 연결 풀 분리, 동시 처리 상한 (Part E), Redis 입장 토큰 (Part F)
- L1의 2,500명·5,000명·한계 탐색과 구성별 전체 비교표, 운영 시스템 권고 (Part G)
- 단지서버 연동. 지연만 있는 가짜를 쓴다
- 서버를 여러 대로 늘리는 실험 (phase 2)
