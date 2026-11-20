# Phase 1 Part D — DB만으로 어디까지 되는가: 상한과 구조별 비용 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** DB만 쓰는 권장 구조(L1)가 서버 1대에서 어디까지 감당하고(단지 1개 × 1,500명, 단지 6개 × 1,500명, 그 너머) 어느 층에서 먼저 막히는지를 찾고, 흔한 구조적 선택(세고 나서 넣기, 외부 호출 중 연결 점유, 반마다 세는 조회)이 각각 얼마만큼의 비용인지를 같은 부하로 잰다.

**Architecture:** 두 갈래로 잰다. 첫째, L1을 부하 사다리(단지 1개 × 1,500명 → 단지 6개 × 1,500명 → 한 단지에 몰리는 극한 → 단지 수를 늘리는 극한)로 재고, 막힌 지점에서 연결 풀 크기를 바꿔 본다. 둘째, 판정기에 "세고 나서 넣는" 방식과 단지서버를 흉내 낸 지연, 반마다 세는 조회를 설정으로 추가해 하나씩 얹어 본다. 기본값은 모두 지금의 L1이다. 서버는 실제 설정과 층별 수치(처리 중인 요청, 연결 풀 사용량, 판정이 연결을 쥔 시간)를 지표로 내보낸다. 결과는 phase 1의 구조 설계서(DB 설계, 쿼리, 백엔드 구조)에 모은다.

**Tech Stack:** Rust(axum 0.8, sqlx, tokio), MySQL 8.4, Prometheus, k6, bash + jq, Docker Compose, GNU Make.

**Spec:** [PLAN.md](../../../PLAN.md)의 "개정 3의 요지"(목적, 단계 구성, 부하 사다리), 2장(불변 조건), 9장(측정 규칙). [phase1/notes/PLAN.md](../PLAN.md) 1장(질문), 5장(실험 구성), 7장(측정 목록), 8장(완료 기준), 12장(넘긴 항목). 작업 지침은 [CLAUDE.md](../../../CLAUDE.md). 앞선 결과는 [reports/l1-1500.md](../reports/l1-1500.md).

## 이 Part의 목적

phase 1은 **DB만 쓰는 구조**(전통적인 방법)의 설계와 상한을 찾는다. 이 Part가 답할 질문은 둘이다.

1. **DB만으로 어디까지 되는가.** Part C에서 단지 1개 × 1,500명은 너무 쉬웠다. 부하 사다리를 올려 상한을 찾고, 막힌 지점에서 어느 층(서버, DB 연결, 쿼리와 잠금)이 먼저 막히는지를 본다. 내년 목표(단지 6개 × 1,500명)를 DB만으로 감당하는지가 여기서 처음 답해진다.
2. **구조적 선택 하나하나는 얼마짜리인가.** "세고 나서 넣기", "외부 호출 중 연결 점유", "반마다 세는 조회"를 하나씩 얹어 비용을 잰다. 이것이 "DB 설계와 쿼리와 백엔드가 왜 이 구조여야 하는가"의 근거다.

읽을 때의 주의:

- 구조적 선택의 항목들은 운영 시스템을 직접 본 것이 아니라 흔한 방식을 가정한 것이다 **[가정]**. "운영 장애의 원인이 이것이다"는 말하지 않는다. "이런 구조는 이만큼 비싸다"를 말한다.
- 서버 1대, 노트북의 Docker, 부하 발생기와 같은 장비다. 상한의 절대 숫자는 운영의 숫자가 아니다. **어느 층이 먼저 막히는가**와 **구성 사이의 비율**이 결과다.
- 한 단지에 1만 명이 몰리는 것은 현실의 모양이 아니다. 구조가 버티는 극한을 보기 위한 부하다.

## 확인을 받는 지점 (CLAUDE.md "작업 방식")

계획의 승인은 아래 작업들의 승인이 아니다. **실행 직전에 따로 확인받는다.**

| 지점 | 무엇을 확인받는가 |
|---|---|
| 각 Task의 마지막 "커밋" 단계 | 변경 파일 목록과 커밋 메시지. 사용자가 직접 커밋해도 된다 |
| Task 2, 5의 시험 실행 | `make measure`가 가상 데이터를 지우고 다시 만든다 |
| Task 6, 7의 측정 전체 | 실행 목록, 번마다 초기화한다는 것, 예상 시간 |
| Task 8의 태그 | 태그 이름과 붙일 커밋 |

`git push`는 하지 않는다. `make -n`을 `measure`, `smoke`, `e2e`에 쓰지 않는다.

## Global Constraints

- 전부 Docker 안에서 실행한다. 호스트에는 Docker, make, git만 필요하다.
- **기본값은 L1이다.** 새 환경 변수를 하나도 주지 않으면 동작이 Part C와 같아야 한다. 기존 테스트 164개가 그대로 통과한다.
- **한 번에 하나만 바꾼다.** 구조적 선택의 항목은 각각 따로 켜고 끌 수 있어야 한다.
- **비용을 재려고 넣는 경로(`legacy`, 연결을 쥔 채 기다리기, 반마다 세기)는 일부러 나쁘게 만든 것이다. 고치지 않는다.** 다만 불변 조건 1~2(정원, 중복, 상한, 시간 겹침)는 어느 구성에서도 지켜야 한다. 정원 초과를 내는 구성은 비교 대상이 될 수 없다.
- **DB의 최종 방어선은 그대로 둔다**: 정원 CHECK, (반, 사용자) 유일, 상한 CHECK, 시간 칸 유일, 멱등 키 유일. `legacy` 판정도 이 제약들을 건드리지 않는다.
- 잘못된 설정값은 기본값으로 넘어가지 않고 **서버 시작을 실패**시킨다. 오타 하나로 L1을 L0이라고 재는 일이 없어야 한다.
- 보고서에는 Makefile이 넘긴 값이 아니라 **서버가 실제로 쓰고 있는 설정**을 적는다.
- 판정 코드를 고치면 동시 실행 테스트를 20회 반복한다: `make shell`에서 `cargo test -p api --test judge_concurrency -- --test-threads=1`.
- 요청 처리 경로에서 `unwrap`/`expect` 금지. `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` 통과. 쿼리를 바꾸면 `make sqlx-prepare`.
- **무너지는 것은 실패가 아니라 결과다.** 한계 찾기에서 서버가 시간 초과를 내는 실행은 유효한 측정이다. 무효인 것은 부하 발생기가 제 몫을 못 한 실행과 정합성이 깨진 실행뿐이다.
- 측정: 각 구성은 3회 재고 중앙값과 범위를 적는다. p99의 두세 배 차이는 구성의 차이로 읽지 않는다(Part C의 관찰). 정합성이 깨진 실행의 수치는 무효다.
- 주석·문서는 한국어, 식별자는 영어. 최상위 단계는 phase, 부하의 시간 구간은 period라고 부른다.

## Review Focus

1. **`legacy` 판정이 동시 요청에서 정원을 넘긴다** — 마지막 한 자리에 여러 요청이 동시에 들어와도 확정 수가 정원을 넘지 않는다. 교착으로 되돌려진 요청은 재시도하거나 `BUSY`로 끝난다. (Task 3)
2. **잘못된 설정값이 조용히 기본값이 된다** — `JUDGE=legcy` 같은 값은 시작을 실패시킨다. 보고서는 서버가 내보낸 설정을 적는다. (Task 1, 5)
3. **지연 중에 클라이언트가 먼저 포기한다** — 단지서버 지연이 요청 시간 제한보다 길면 클라이언트는 `TIMEOUT`을 받지만 서버는 뒤에 커밋한다. 같은 키로 다시 보내면 그 확정을 돌려받고, 검증 도구는 이 쌍을 위반으로 세지 않는다. (Task 4)
4. **무너지는 서버 앞에서 부하 발생기가 부하를 줄인다** — 응답이 느려져도 조회·평소 트래픽이 정해진 속도로 계속 나간다. 누락이 생기면 무효다. (Task 2)
5. **잔여석 조회 방식을 바꿨더니 값이 달라진다** — 반마다 세는 방식과 묶음 조회가 같은 잔여석을 돌려준다. (Task 4)
6. **서버의 한계가 아니라 부하 발생기의 한계를 서버의 한계로 적는다** — 규모를 올리다 부하 발생기가 먼저 밀리면(전송 지연, 누락, 로그인 미완료) 그 실행은 무효이고, 결론은 "한계는 이 규모 이상"이다. (Task 2, 6)
7. **일부 사용자가 로그인하지 못한 채 오픈을 맞는다** — 오픈 전에 전원이 로그인하지 못하면 부하를 시작하지 않는다. (Task 2)

## File Structure

```
phase1/backend/rust-axum/crates/api/
├── src/config.rs              # (수정) 새 설정 5개와 검증
├── src/metrics.rs             # (수정) 지표 미리 만들기, 설정 지표, 풀 사용량, 트랜잭션 시간, 재시도 수
├── src/routes.rs              # (수정) 풀 사용량 갱신, 지표 미리 만들기 호출, 처리 중인 요청 수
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
shared/loadtest/scenarios/rush.js    # (수정) 가상 사용자 수 산정, 오픈 전 로그인 구간, 여러 단지
phase1/scenarios/phase1_scale.toml   # 단지 1개, 계정 12,000개
phase1/scenarios/phase1_multi.toml   # 단지 12개, 단지마다 계정 3,500개
shared/scripts/server-metrics.sh     # (수정) 설정, 풀 사용량, 트랜잭션 시간, 재시도 수
shared/scripts/measure-report.sh     # (수정) 서버 설정 절, 넘긴 항목 두 가지
phase1/notes/reports/          # 상한과 구조별 비용의 보고서와 관찰
phase1/notes/design-guide.md   # DB만 쓰는 구조의 설계서 (Part D에서 첫 판, Part E에서 완성)
```

---

### Task 1: 설정과 층별 서버 지표

어느 층이 먼저 막히는지를 서버 지표로 가리려면, 지표가 폭주의 첫 순간을 놓치지 않아야 하고(Part C에서 넘긴 항목), 서버가 어떤 설정으로 떠 있는지 밖에서 볼 수 있어야 한다. 이 Task는 설정값을 읽기만 한다. 동작은 Task 3, 4에서 바뀐다.

**Files:**
- Modify: `api/src/config.rs`, `api/src/metrics.rs`, `api/src/routes.rs`, `api/src/main.rs`, `api/src/lib.rs`, `api/tests/http.rs`, `api/tests/common/mod.rs`, `phase1/docker-compose.yml`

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
    - `http_in_flight_requests` — 지금 처리 중인 요청 수. 요청 추적 미들웨어가 들어올 때 올리고 나갈 때 내린다(처리기가 중간에 버려져도 내려가도록 가드로 둔다).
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
    - `in_flight_gauge_returns_to_zero`: 요청 여러 개를 보낸 뒤 `/metrics`의 `http_in_flight_requests`가 1이다(`/metrics` 요청 자신). 처리기가 오류로 끝난 요청 뒤에도 같다.
- [ ] **Step 2: 실패 확인.** Run: `make shell`에서 `cargo test -p api --lib config && cargo test -p api --test http` — Expected: 새 테스트 7개 FAIL(컴파일 실패 포함).
- [ ] **Step 3: 구현.** `on`/`off` 해석은 한 함수로 둔다. 연결 대기 시간은 `main.rs`의 상수 대신 설정값을 쓴다.
- [ ] **Step 4: 통과 확인.** Run: `make lint && make test` — Expected: 전체 통과, 기존 164개에 새 테스트가 더해진다.
- [ ] **Step 5: 시작 실패 확인.** Run: `JUDGE=legcy make api; make api-logs | tail -3; make api-stop` — Expected: API가 준비 상태가 되지 못하고, 로그에 `환경 변수 JUDGE의 값이 잘못됐다: legcy`가 있다.
- [ ] **Step 6: 커밋 (사용자 확인 후)** — `feat(api): L0 설정을 읽고, 실행 설정·풀 사용량·판정 시간을 지표로 내보낸다`

### Task 2: 규모를 올려도 제 몫을 하는 부하 발생기

지금의 부하 발생기는 두 가지 때문에 규모를 올릴 수 없다. 조회·평소 트래픽 흐름이 가상 사용자를 1초 치만 미리 만들어, 서버가 느려지면 요청이 누락된다. 그리고 모든 가상 사용자가 로그인 토큰 전체를 한 벌씩 가져, 1만 명에서는 메모리가 감당하지 못한다. 한계를 재려면 부하 발생기가 서버보다 먼저 무너지면 안 된다.

**Files:**
- Create: `phase1/scenarios/phase1_scale.toml`, `phase1/scenarios/phase1_multi.toml`
- Modify: `shared/loadtest/scenarios/rush.js`, `shared/loadtest/scenarios/selftest.js`, `shared/loadtest/lib/arrival.js`, `shared/scripts/measure-report.sh`, `phase1/Makefile`

**Interfaces:**
- Produces:
  - 일정 속도 흐름의 가상 사용자 수: `vusFor(rate, timeoutMs) = ceil(rate × timeoutMs / 1000 × 1.1)`. 미리 만드는 수와 최대 수를 같게 한다(실행 중에 새로 만들지 않는다). 모든 요청이 `REQUEST_TIMEOUT_MS` 안에 끝나므로 이 수면 서버가 아무리 느려도 누락이 생기지 않는다. 누락이 생기면 부하 발생기 쪽 문제이고 무효다.
  - **로그인을 준비 단계에서 가상 사용자 쪽으로 옮긴다.** 준비 단계는 단지마다 관리자 1명, 평소 트래픽용 20명, 조회용 40명만 로그인시키고 그 토큰만 넘긴다. 예약 흐름의 가상 사용자는 자기 계정으로 직접 로그인한다. 조회 흐름은 조회용 계정의 토큰을 돌려 쓴다(서버가 하는 일은 누가 조회하든 같다 [가정]).
  - **여러 단지**: `COMPLEXES=<n>`이면 접속자를 단지에 고르게 나눈다(`USERS`는 합계). 조회와 평소 트래픽도 단지에 고르게 나눈다. 평소 트래픽의 요청에는 단지 번호 태그(`complex`)를 붙여, 폭주하는 단지와 그렇지 않은 단지를 나눠 볼 수 있게 한다. `RUSH_COMPLEXES=<m>`(기본은 전부)이면 앞의 m개 단지만 예약 폭주를 내고 나머지는 평소 트래픽과 조회만 낸다(불변 조건 4를 보기 위함).
  - 시간 구성: 부하 시작 → **로그인 구간**(`LOGIN_WINDOW_SEC`, 기본 20초. 사용자마다 구간 안의 정해진 시점에 로그인한다) → **조용한 구간**(`OPEN_IN_SEC`, 기본 30초. 조회와 평소 트래픽만 있다. 구간 `pre`는 여기만 센다) → 오픈. 로그인 구간의 평소 트래픽은 새 구간 태그 `login`으로 따로 센다.
  - 로그인에 실패했거나 오픈 5초 전까지 로그인을 끝내지 못한 사용자가 한 명이라도 있으면 `exec.test.abort()`로 전체를 멈춘다. 보고서는 "무효(로그인 미완료)"다.
  - 새 환경 변수: `LOGIN_WINDOW_SEC`(기본 20), `RUSH_COMPLEXES`.
  - `phase1_scale.toml`: `phase1_base.toml`과 같고 `users_per_complex = 12000`만 다르다. 좌석은 750석 그대로다(경쟁만 세진다) **[가정]**.
  - `phase1_multi.toml`: `phase1_base.toml`과 같고 `complexes = 12`만 다르다. 단지마다 계정 3,500개, 50반, 750석이다.
  - 보고서의 부하 발생기 절에 추가: 가상 사용자 최대 사용 수, 로그인 구간의 로그인 p99, k6 컨테이너의 메모리 최댓값. 메모리는 Makefile이 부하가 도는 동안 2초마다 `docker stats --no-stream`의 한 줄을 `out/loadgen-stats.txt`에 남기고, 보고서가 최댓값을 읽는다.
  - 보고서의 넘긴 항목 두 가지: "확정을 얻은 사용자 비율"을 "확정을 얻은 사용자 비율(취소 전)"으로, 값이 없는 지표는 요약 표에서 0이 아니라 "없음"으로.

- [x] **Step 1: 자체 검사 추가.** `selftest.js`에: `vusFor(300, 10000) === 3300`, `vusFor(50, 10000) === 550`, `vusFor(1, 100) === 1`. 로그인 시점 함수 `loginAtMs(seed, index, windowMs)`가 0 이상 `windowMs` 미만이고 같은 인자에 같은 값을 준다. 함수는 `lib/arrival.js`에 둔다. Run: `make loadtest-selftest` — Expected: 함수가 없어 실패.
- [x] **Step 2: 구현.** Run: `make loadtest-selftest` — Expected: `selftest 통과`.
- [x] **Step 3: 로그인 미완료에서 멈추는지 확인 (DB를 바꾸지 않는다).** 계정 수보다 많은 `USERS`로 실행한다. Expected: 로그인 실패로 멈추고 예약 기록 0건.
- [x] **Step 4: 1,500명에서 Part C와 같은 범위인지 확인 (사용자 확인 후 — 가상 데이터를 다시 만든다).** Run: `make measure NAME=d-loadgen-1500` — Expected: "유효, 정합성 통과", 누락 0건, 전송 지연 p99 10ms 미만, 자리를 잡은 사용자의 대기 중간값 4~6ms, 평소 트래픽 폭주 구간 p99 3~6ms. 벗어나면 부하 발생기가 서버의 자원을 빼앗는 것이므로 수치를 기록하고 사용자에게 알린다.
- [x] **Step 5: 큰 규모를 낼 수 있는지 확인 (사용자 확인 후).** Run: `make measure NAME=d-loadgen-10000 USERS=10000 SCENARIO=scenarios/phase1_scale.toml`, 이어서 `make measure NAME=d-loadgen-6x1500 USERS=9000 COMPLEXES=6 SCENARIO=scenarios/phase1_multi.toml` — 서버가 무너져도 된다. 볼 것은 부하 발생기다: 전송 지연 p99 200ms 미만, 누락 0건, 로그인 전원 완료, k6 메모리가 Docker 할당량의 절반 미만. 넘으면 이 장비에서 낼 수 있는 최대 규모를 5,000 → 7,500 순으로 찾아 기록하고, Task 6의 목록을 그에 맞춘다. 여러 단지 실행에서는 단지마다 예약 기록이 있고 정합성 위반이 0건인지도 본다.
- [x] **Step 6: 커밋 (사용자 확인 후)** — `03dcba3 feat(loadtest): 규모를 올려도 제 몫을 하는 부하 발생기`

**Step 5의 결과 (2026-11-20).** 처음 계획대로는 큰 규모를 낼 수 없었다. 부하 발생기를 고치고 Docker 메모리를 늘려 다시 쟀다.

| 측정 | 조건 | 판정 | 전송 지연 p99 | k6 메모리 |
|---|---|---|---|---|
| `d-loadgen-10000` | Docker 메모리 15.7GB | 무효 (누락 5건) | 2,143ms | 9.3GB |
| `d-loadgen-6x1500` | 15.7GB | 무효 | 216ms | 8.5GB |
| `d-loadgen-5000` | 15.7GB | 유효 | 3.9ms | 4.2GB |
| `d-loadgen-7500` | 15.7GB | 유효 | 3.8ms | 6.4GB |
| `d-loadgen3-1500` | 본문 버림, 15.7GB | 유효 (Part C와 같은 범위: 확정 745건, 대기 중간값 4.3ms) | 4.0ms | 1.1GB |
| `d-loadgen3-6x1500` | 본문 버림, 가상 사용자 일부만 미리, 15.7GB | 무효 (누락 101건) | 1,649ms | 7.4GB |
| `d-loadgen4-6x1500` | 본문 버림, 전부 미리, **24GB** | 유효 | 4.5ms | 8.9GB |
| `d-loadgen4-10000` | 같음 | 무효 | 348ms | 9.3GB |
| `d-loadgen4-9000` | 같음 (한 단지) | 유효 | 39ms | 7.8GB |

- **바꾼 것**: 조회와 평소 트래픽은 응답 본문을 받지 않는다(빈자리를 찾는 조회만 받는다). 시나리오 코드의 예외를 `script_errors`로 세고 1건이라도 있으면 무효다(본문을 버리다 빈자리 조회가 예외로 끝난 실행 `d-loadgen2-*`가 유효로 판정된 일이 있었다). `STEADY_PREALLOC_MS`로 미리 만드는 가상 사용자 수를 줄일 수 있지만, 실행 중에 가상 사용자를 만드는 작업이 CPU를 먹어 서버가 느려질수록 부하 발생기도 밀렸다(`d-loadgen3-6x1500`). 기본은 전부 미리 만든다.
- **이 장비에서 낼 수 있는 최대 규모: 9,000명** (Docker CPU 14개, 메모리 24GB. 부하 발생기와 시스템이 같은 장비). 10,000명은 CPU가 모자라 전송 지연이 기준을 넘는다. 9,000명에서 이미 전송 지연이 39ms로 올라와, Task 6에서 반복하면 무효가 섞일 수 있다.
- **실행 조건**: 9,000명 규모는 Docker 메모리 24GB가 필요하다(k6가 가상 사용자 하나에 약 0.5MB). 15.7GB에서는 7,500명까지다.
- **Task 6에 주는 영향**: ③은 2,500 / 5,000 / 7,500 / 9,000명, ④(18,000명)는 이 장비로 잴 수 없다.
- 위 측정의 서버 수치는 부하 발생기 확인용이며 상한의 근거로 쓰지 않는다. 상한은 Task 6에서 3번씩 잰다.

- [ ] **Step 7: 커밋 (사용자 확인 후)** — `feat(loadtest): 9,000명까지 낼 수 있게 부하 발생기를 가볍게 하고 Task 6 목록을 맞춘다`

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

- [x] **Step 1: 실패하는 테스트 작성**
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
- [x] **Step 2: 실패 확인.** Run: `cargo test -p api --test judge_legacy --test judge_concurrency` — Expected: 컴파일 실패.
- [x] **Step 3: 구현.** 3번의 `FOR UPDATE`는 일부러 넓게 잠근다(그 반의 확정 행 전체와 사이 구간). `atomic`의 잠금 순서 규칙은 `legacy`에 적용하지 않는다. 두 방식을 한 서버에서 섞어 쓰지 않으므로 서로 교착할 일은 없다.
- [x] **Step 4: 통과 확인.** Run: `make sqlx-prepare && make lint && make test` — Expected: 전체 통과.
- [x] **Step 5: 동시 실행 테스트 20회 반복.** Run: `make shell`에서 `for i in $(seq 20); do cargo test -p api --test judge_concurrency -- --test-threads=1 || break; done` — Expected: 20회 모두 통과. 한 번이라도 실패하면 그 실패가 정원 초과인지(구현 오류) 재시도 소진인지(단언이 너무 빡빡함)를 가려서 고친다.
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

- [x] **Step 1: 실패하는 테스트 작성**
  - `tests/judge_legacy.rs`(두 방식 모두로 돈다):
    - `in_tx_delay_holds_the_connection`: 풀 크기 1, 지연 300ms, `in_tx` 켬. 예약 하나를 시작하고 50ms 뒤 `pool.try_acquire()`가 `None`이다. 예약이 끝나면 `Some`이다.
    - `after_commit_delay_releases_the_connection`: 같은 조건에 `in_tx` 끔. 50ms 뒤 `pool.try_acquire()`가 `Some`이고, DB에는 이미 확정이 있다. 예약의 응답은 300ms가 지난 뒤에 온다.
    - `rejections_are_not_delayed`: 지연 500ms, 매진된 반에 대한 요청이 200ms 안에 `SOLD_OUT`으로 끝난다.
    - `caller_gives_up_but_the_confirmation_stands`: 지연 500ms, `in_tx` 켬. 호출을 100ms 시간 제한으로 감싸면 시간 초과가 난다. 1초 뒤 같은 키로 다시 부르면 `Confirmed { replayed: true }`이고, 확정 수는 1이다.
  - `tests/http_catalog.rs`:
    - `per_class_availability_matches_the_counter`: 예약 몇 건과 취소 한 건을 만든 뒤, 두 조회 방식으로 만든 앱의 `/availability` 응답에서 `classes` 배열이 같다.
  - `tests/http_reservations.rs`:
    - `uncertain_then_replayed_is_not_a_violation`: 위의 포기 뒤 재응답 흐름을 기록 파일로 만들어(`TIMEOUT` → 같은 키의 `CONFIRMED` 200) 검증 도구를 돌리면 위반 0건, `uncertain_pairs == 0`.
- [x] **Step 2: 실패 확인.** Run: `cargo test -p api --test judge_legacy --test http_catalog --test http_reservations` — Expected: 새 테스트 FAIL.
- [x] **Step 3: 구현.**
- [x] **Step 4: 통과 확인.** Run: `make sqlx-prepare && make lint && make test` — Expected: 전체 통과. 이어서 Task 3 Step 5의 20회 반복을 다시 돈다. — 결과: 테스트 203개 통과, 동시 실행 20/20. sqlx는 트랜잭션이 끝난 뒤 연결을 별도 작업에서 풀로 돌려주므로, "연결을 돌려준다" 확인은 짧게 기다려 얻는 방식으로 쓴다.
- [ ] **Step 5: 커밋 (사용자 확인 후)** — `feat(api): 단지서버를 흉내 낸 지연과 반마다 세는 잔여석 조회를 설정으로 추가`

### Task 5: 구성 묶음, 보고서, 설계서의 틀

**Files:**
- Create: `phase1/notes/design-guide.md`
- Modify: `phase1/Makefile`, `shared/scripts/server-metrics.sh`, `shared/scripts/measure-report.sh`, `shared/scripts/summary.sh`

**Interfaces:**
- Consumes: Task 1의 지표.
- Produces:
  - `make measure NAME=… CONFIG=<묶음>` — 묶음이 API의 환경 변수를 정한다. 개별 변수를 함께 주면 그 값이 이긴다.

    | `CONFIG` | `JUDGE` | `UPSTREAM_DELAY_MS` | `UPSTREAM_IN_TX` | `AVAILABILITY` | `DB_ACQUIRE_TIMEOUT_MS` |
    |---|---|---|---|---|---|
    | `L1` (기본) | `atomic` | `0` | `off` | `counter` | `3000` |
    | `L0` | `legacy` | `200` | `on` | `per_class` | `30000` |

    연결 풀 크기(`DB_MAX_CONNECTIONS`, 기본 50)는 묶음에 넣지 않고 따로 준다. 부하 쪽 설정(`USERS`, `COMPLEXES`, `LOGIN_WINDOW_SEC` 등)도 묶음과 무관하다.

    그 밖의 `CONFIG` 값은 오류로 끝난다. 보고서의 "구성" 칸은 `CONFIG` 값에, 개별로 바꾼 변수가 있으면 그것을 덧붙여 적는다(예: `L1 + JUDGE=legacy`).
  - `server.json`에 추가: `http_in_flight_max`, `config`(서버의 `app_config_info` 라벨), `pool_in_use_max`(`max_over_time(db_pool_connections{state="in_use"}[구간])`), `judge_tx_p99_s`(작업별, 5초 창 p99의 최댓값), `judge_retries`(작업/이유별 누적값).
  - 보고서:
    - 실행 조건에 "서버가 쓰는 설정" 표(서버가 내보낸 값). Makefile이 넘긴 값과 다르면 **무효**(이유: "설정 불일치"). 비교를 위해 Makefile은 묶음을 푼 뒤의 다섯 값을 보고서 스크립트에 환경 변수로 넘긴다.
    - 서버 절을 층별로 나눈다. **서버**: 처리 중인 요청 최댓값. **DB 연결**: 풀 사용량 최댓값(전체 중 몇 개), 연결 대기 p99, MySQL 연결 수와 실행 중인 스레드. **SQL과 잠금**: 판정 트랜잭션이 연결을 쥔 시간의 p99, 행 잠금 대기, 재시도 수, 쿼리 수.
    - Task 1에서 지표를 미리 만들었으므로 "서버가 잰 응답 시간은 폭주의 첫 순간을 놓친다"는 설명을 지운다. 지우기 전에 Step 3에서 서버 쪽 건수와 사용자 쪽 건수가 맞는지 확인한다.
  - 요약 표의 지표에 추가: 예약 요청 중 시간 초과의 비율, `BUSY`의 비율, 처리 중인 요청 최댓값, 풀 사용량 최댓값, 판정 트랜잭션 시간 p99, 재시도 수, 평소 트래픽 p99의 폭주 구간 ÷ 오픈 전, 오픈부터 좌석이 다 팔릴 때까지 걸린 시간(응답 기록에서 마지막 새 확정의 시각 − 오픈 시각).
  - `make summary`에 `BY=<설정 이름>` 선택 인자: 이름이 아니라 그 설정값(예: `users`, `db_max_connections`)으로 묶어, 규모나 풀 크기에 따른 변화를 한 표의 열로 놓는다.
  - 여러 단지 실행의 보고서: 단지별 확정 수와, 평소 트래픽의 p99를 폭주하는 단지와 그렇지 않은 단지로 나눈 표.
  - `design-guide.md`의 틀. 제목은 "phase 1 구조 설계서 — DB만 쓰는 예약 시스템". 맨 위에 "규모별 결과" 표(부하 사다리의 단마다: 감당 여부, 자리를 잡은 사용자의 대기, 평소 트래픽에 준 영향, 먼저 막힌 층)를 둔다. 그 아래 세 절: **DB 설계**(테이블, DB에 두는 제약, 색인), **쿼리**(좌석 판정, 트랜잭션의 범위와 잠금 순서, 피해야 할 쿼리), **백엔드 구조**(연결 풀의 크기와 나누는 법, 동시 처리 상한과 거절, 외부 호출의 위치, 조회 처리). 절마다 "권고 / 근거(보고서 링크) / 아직 모르는 것"을 둔다. 끝에 "phase 2로 넘기는 것"(DB만으로 넘지 못한 지점). 측정으로 답한 칸만 채운다. Part C의 결과로 첫 줄을 채운다.

- [ ] **Step 1: 스크립트와 Makefile 수정.**
- [ ] **Step 2: 판정 확인 (가짜 산출물, DB를 건드리지 않는다).** `RUN_DIR`에 준비한 파일로: (가) `server.json`의 `config.judge`가 `atomic`인데 `JUDGE=legacy`로 호출 → "무효(설정 불일치)". (나) `config`가 없는 `server.json` → "무효(서버 설정을 읽지 못함)". (다) 값이 맞음 → 유효. 임시 파일은 `phase1/out/` 아래에 만든다.
- [ ] **Step 3: 작은 규모로 두 묶음을 끝까지 (사용자 확인 후 — 가상 데이터를 다시 만든다).** 계정 200개짜리 가상 데이터(`scenarios/phase1_dev.toml`), `USERS=100 USERS_PER_COMPLEX=200 OPEN_IN_SEC=10 CANCEL_AFTER_SEC=15 REGRAB_SEC=10`으로 `CONFIG=L1`과 `CONFIG=L0`을 한 번씩. Expected:
  - 둘 다 정합성 위반 0건. L0 보고서의 설정 표가 `legacy`, `200`, `on`, `per_class`, `30000`이다.
  - L1에서 서버가 잰 예약 응답 건수(`http_request_duration_seconds_count`)가 사용자 쪽 예약 요청 수와 같다(첫 순간을 놓치지 않는다).
  - L0에서 판정 트랜잭션 시간 p99가 200ms 이상이다.
- [ ] **Step 4: 커밋 (사용자 확인 후)** — `feat: 구성 묶음(CONFIG=L0)과 서버 설정·풀 사용량 보고`

### Task 6: 측정 — DB만 쓰는 권장 구조의 상한

**Files:**
- Create: `phase1/notes/reports/limit-*.md`(실행별 보고서와 요약), `phase1/notes/reports/db-only-limit.md`(관찰)

**Interfaces:**
- Consumes: Task 2의 부하 발생기와 가상 데이터, Task 5의 `make measure`, `make summary BY=…`.
- Produces: 측정 목록. 구성은 L1(권장 구조), 각 3회. 부하는 전체 계획의 사다리다.

  | 단 | 부하 | 가상 데이터 | 실행 |
  |---|---|---|---|
  | ① | 단지 1개 × 1,500명 | `phase1_scale.toml` | 3 |
  | ② | 단지 6개 × 1,500명 (9,000명, 4,500석) | `phase1_multi.toml` | 3 |
  | ③ | 단지 1개에 2,500 / 5,000 / 7,500 / 9,000명 (750석) | `phase1_scale.toml` | 12 |
  | ④ | 단지 12개 × 1,500명 (18,000명, 9,000석) | — | 재지 않는다 |
  | 연결 풀 | `DB_MAX_CONNECTIONS` 10 / 200 (50은 위의 결과를 쓴다) | 아래 지점 | 6 |

  - ③과 ④의 상한은 Task 2 Step 5에서 확인한 부하 발생기의 최대 규모(이 장비에서 9,000명)다. ③의 10,000명과 ④는 부하 발생기가 낼 수 없어 재지 않고, 보고서에 "부하 발생기의 한계로 재지 못함"으로 적는다. 더 큰 규모는 부하 발생기를 다른 장비에 두어야 잴 수 있다.
  - 실행 조건: Docker 메모리 24GB(9,000명 규모에 필요). 보고서의 실행 환경에 적힌다.
  - "감당했다"의 기준(이 계획이 정한 문턱): 예약 요청 중 시간 초과와 `BUSY`가 1% 미만이고, 자리를 잡은 사용자의 대기 p95가 3초 미만이고, 평소 트래픽의 폭주 구간 p99가 오픈 전의 5배 미만이다. 하나라도 벗어나면 "막혔다"고 적는다.
  - 연결 풀 묶음의 지점: 처음 막힌 단. 한 번도 막히지 않으면 가장 큰 단.
  - 모두 24번이다.

- [ ] **Step 1: 실행 전 확인 (사용자).** 위 목록, "번마다 가상 데이터를 지우고 다시 만든다", 예상 시간(Task 2 Step 5에서 잰 시간으로 어림한다)을 보여 주고 확인받는다. 다른 프로젝트의 컨테이너를 내려 둘지도 묻는다.
- [ ] **Step 2: ①~③의 18번.** `make summary BY=users` 등으로 단마다의 표를 만든다.
- [ ] **Step 3: 무효인 실행의 처리.** 부하 발생기 쪽 무효(전송 지연, 누락, 로그인 미완료)가 나온 단은 "부하 발생기의 한계"로 적고 그 위는 재지 않는다. 정합성 위반이 나오면 측정을 멈추고 원인을 찾는다.
- [ ] **Step 4: 중간 보고 (사용자).** 단마다 감당했는지, 막혔다면 어느 층의 수치가 먼저 나빠졌는지를 알린다. 연결 풀 묶음의 지점을 보여 주고 확인받는다.
- [ ] **Step 5: 연결 풀 묶음 6번.**
- [ ] **Step 6: 관찰 기록** (`db-only-limit.md`). 숫자로 답할 것:
  - **DB만 쓰는 구조의 상한은 어디인가.** 사다리의 단마다 감당 여부를 한 표에 놓는다. 내년 목표(② 단지 6개 × 1,500명)를 DB만으로, 서버 1대로 감당하는지를 따로 답한다.
  - 한 단지에 몰릴 때(③)와 여러 단지에 퍼질 때(②, ④)는 같은 접속자 수에서 무엇이 다른가. 같은 좌석을 두고 겨루는 것과 단지별로 나뉘는 것의 차이다.
  - 막힌 지점에서 무엇이 먼저 나빠졌는가: 처리 중인 요청 수, 연결 풀 사용량과 연결 대기, 판정이 연결을 쥔 시간, 행 잠금 대기, MySQL의 실행 중인 스레드. 층별 수치를 규모에 따라 한 표에 놓는다.
  - 좌석이 다 팔릴 때까지 걸린 시간과, 그 뒤 "매진"을 응답하는 데 든 비용. 좌석은 정해져 있고 요청은 규모에 비례해 늘므로 대부분의 요청은 거절이다.
  - 한 단지의 폭주가 다른 단지와 평소 트래픽에 번졌는가(불변 조건 4, 5).
  - 연결 풀은 몇 개가 적당했는가. 너무 작을 때와 너무 클 때 각각 무엇이 나빠졌는가.
  - 부하 발생기의 한계는 어디였고, 그것이 결론을 어떻게 제한하는가.
- [ ] **Step 7: 커밋 (사용자 확인 후)** — `docs(phase1): DB만 쓰는 구조의 상한 보고서`

### Task 7: 측정 — 구조적 선택의 비용

**Files:**
- Create: `phase1/notes/reports/cost-*.md`(실행별 보고서와 요약), `phase1/notes/reports/structure-cost.md`(관찰)

**Interfaces:**
- Consumes: Task 3, 4의 설정, Task 5의 `make measure CONFIG=…`, Task 6의 ① 결과(기준).
- Produces: 측정 목록. 부하는 ① 단지 1개 × 1,500명, 각 3회.

  | 이름 | 설정 | 얹는 선택 |
  |---|---|---|
  | (기준) | `CONFIG=L1` | 없음. Task 6의 ① 결과를 쓴다 |
  | `cost-legacy` | `L1` + `JUDGE=legacy` | 세고 나서 넣는 판정 |
  | `cost-intx200` | `L1` + `UPSTREAM_DELAY_MS=200 UPSTREAM_IN_TX=on` | 외부 응답을 기다리는 동안 연결과 잠금을 쥔다 |
  | `cost-aftertx200` | `L1` + `UPSTREAM_DELAY_MS=200` | 같은 지연을 연결을 돌려준 뒤에 기다린다 |
  | `cost-perclass` | `L1` + `AVAILABILITY=per_class` | 잔여석을 반마다 센다 |
  | `cost-l0` | `CONFIG=L0` | 위의 나쁜 선택을 모두 |

  모두 15번이다.

- [ ] **Step 1: 실행 전 확인 (사용자).** 위 목록과 예상 시간(시간 초과를 기다리는 구성은 한 번에 더 걸린다. `cost-l0` 한 번을 먼저 돌려 시간을 잰다)을 보여 주고 확인받는다.
- [ ] **Step 2: 5개 구성 15번.**
- [ ] **Step 3: 무효인 실행의 처리.** 정합성 위반이 나오면 측정을 멈추고 원인을 찾는다(어느 구성도 불변 조건 1~2를 지켜야 한다). 부하 발생기 쪽 무효는 원인을 기록하고 그 구성을 다시 잰다.
- [ ] **Step 4: 관찰 기록** (`structure-cost.md`). 숫자로 답할 것:
  - 각 선택을 얹었을 때 기준 대비 무엇이 몇 배가 됐는가: 자리를 잡은 사용자의 대기, 시간 초과와 `BUSY`의 비율, 평소 트래픽의 p99, 좌석이 다 팔릴 때까지의 시간. 구성을 열로 놓은 표 하나.
  - 왜 그런가를 서버 수치로: 판정이 연결을 쥔 시간, 풀 사용량, 연결 대기, 행 잠금 대기, 교착 재시도, 쿼리 수.
  - 같은 200ms 지연이라도 연결을 쥐고 기다릴 때와 돌려주고 기다릴 때의 차이. 이것이 "외부 호출은 트랜잭션 밖에서"의 근거다.
  - "세고 나서 넣기"와 "조건부 갱신"의 차이. 이것이 DB 설계와 쿼리의 근거다.
  - 모두 얹었을 때(L0)는 각각을 더한 것보다 얼마나 더 나쁜가.
  - 어느 구성에서도 정합성이 지켜졌는가. 결과를 모르는 요청은 몇 건이고 최종 상태는 무엇이었는가.
  - 이 결과가 말해 주지 않는 것: 항목들은 가정이고, 지연 200ms와 고정값이라는 것도 가정이다. 운영 장애의 원인을 가리키는 것이 아니다.
- [ ] **Step 5: 커밋 (사용자 확인 후)** — `docs(phase1): 구조적 선택의 비용 보고서`

### Task 8: 설계서의 첫 판과 마무리

**Files:**
- Modify: `phase1/notes/design-guide.md`, `CLAUDE.md`, `phase1/notes/PLAN.md`, `phase1/notes/plans/part-d-baseline-l0.md`

- [ ] **Step 1: 설계서 채우기.** Task 6, 7의 결과로 `design-guide.md`의 칸을 채운다. 각 문장 끝에 근거가 되는 보고서를 링크한다. 측정하지 않은 것은 "아직 모르는 것"에 적고 답을 쓰지 않는다. 이번에 채우는 것: "규모별 결과" 표의 DB만 쓰는 구조 줄, DB 설계와 쿼리의 권고(조건부 갱신, DB에 두는 제약, 트랜잭션의 범위), 백엔드 구조 중 연결 풀 크기와 외부 호출의 위치. 보호 장치(전용 연결 풀, 동시 처리 상한, 조회 보관)의 칸은 Part E에서 채운다.
- [ ] **Step 2: phase1/notes/PLAN.md.** 9장의 D를 완료로 표시한다. 12장에서 처리한 항목(서버 지표의 첫 순간, 누락 규칙, 부하 발생기의 토큰 메모리, 보고서 이름 두 가지)을 지우고 새로 넘기는 항목을 적는다. Part E가 풀어야 할 것(막힌 지점과 원인)을 적는다.
- [ ] **Step 3: CLAUDE.md.** "현재 상태"를 Part D 완료로. `make measure`의 설명에 `CONFIG`, 새 환경 변수, `make summary BY=`를 넣는다.
- [ ] **Step 4: 이 문서 끝에 "계획에서 달라진 것" 표를 붙인다.**
- [ ] **Step 5: 전체 확인.** Run: `make lint && make test && make web-lint && make web-test && make loadtest-selftest` — Expected: 모두 통과.
- [ ] **Step 6: 커밋 (사용자 확인 후)** — `docs: phase 1 Part D 마무리`
- [ ] **Step 7: 태그 (사용자 확인 후).** 마무리 커밋에 `phase1-part-d`를 설명과 함께 붙인다. 명령을 보여 주고, 사용자가 직접 붙여도 된다.

---

## Part D 완료 기준

- DB만 쓰는 권장 구조가 부하 사다리의 각 단을 감당했는지, 막힌 지점에서 어느 층이 먼저 막혔는지가 수치와 함께 보고서에 있다. 부하 발생기가 먼저 한계에 닿았다면 그 사실과 "상한은 이 규모 이상"이라는 결론이 있다.
- 내년 목표(단지 6개 × 1,500명)를 DB만으로, 서버 1대로 감당하는지에 대한 답이 있다.
- 구조적 선택 네 가지와 모두 얹은 것의 비용이 기준 대비 배수로 있다.
- 어느 구성에서도 정합성 위반이 0건이다. `legacy` 판정이 동시 실행 테스트 20회를 통과한다.
- `phase1/notes/design-guide.md`의 DB 설계, 쿼리, 연결 풀 칸에 답과 근거 링크가 적혀 있다.

## 계획을 쓰며 정한 것 (승인 전에 봐 주실 것)

| 항목 | 정한 내용 | 다른 선택 |
|---|---|---|
| "감당했다"의 기준 | 시간 초과·`BUSY` 1% 미만, 대기 p95 3초 미만, 평소 트래픽 p99 5배 미만 | 기준을 더 엄하게 또는 느슨하게 잡을 수 있다 |
| 한 단지에 몰리는 극한의 좌석 | 750석 그대로, 접속자만 늘린다 | 접속자에 비례해 좌석을 늘리면 "큰 단지"를 재게 된다. 여러 단지(②, ④)가 그 모양을 대신한다 |
| 여러 단지의 모양 | 단지마다 계정 3,500개, 50반, 750석이 같다. 같은 시각에 연다 | 단지마다 크기와 오픈 시각이 다른 모양은 phase 2에서 필요하면 넣는다 |
| 로그인 | 예약하는 가상 사용자가 오픈 전 20초 동안 나눠서 직접 로그인한다 | 준비 단계에서 모두 로그인시키는 지금 방식은 큰 규모에서 메모리가 모자란다 |
| 조회 흐름의 사용자 | 단지마다 조회용 계정 몇십 개의 토큰을 돌려 쓴다 | 접속자 전원이 각자 조회하는 것이 더 현실에 가깝지만 서버가 하는 일은 같다 |
| 잔여석을 반마다 조회 | 서버가 묶음 조회 한 번 안에서 반마다 쿼리를 보낸다 | 화면이 반마다 호출하게 하면 조회 요청이 50배가 되어, 재는 것이 DB가 아니라 요청 수 자체가 된다 |
| `legacy`의 멱등 키 | `atomic`과 같이 처리한다 | 없애면 응답 기록 대조와 겹쳐 누르기 실험을 그 구성에서 할 수 없다 |
| 지연의 위치와 크기 | 기록을 쓴 뒤 커밋 직전, 200ms 고정 | 좌석을 세기 전에 호출하는 구조라면 행 잠금은 쥐지 않고 연결만 쥔다 |
| 서버 수 | 1대 | 여러 대는 phase 2에서 다룬다. 서버 수 × 풀 크기와 DB 최대 연결 수의 관계는 이번에는 계산으로만 적는다 |
| 문서 이름 | 이 파일의 이름(`part-d-baseline-l0.md`)은 처음 쓴 계획의 것이다 | 내용에 맞게 `part-d-limits-and-costs.md`로 바꿀 수 있다(파일 이동이라 확인이 필요하다) |

## 이 계획에 없는 것

- 조회 보관, 예약 전용 연결 풀, 동시 처리 상한 (Part E). 이 Part에서 막힌 지점이 그 필요를 정한다
- HTTP 연결 재사용 실험, 지연 크기를 바꾸는 실험, 구성 × 규모의 전체 실험표 (줄이면서 뺐다)
- Redis: 입장 토큰, 가상 대기실 (phase 2). Kafka (phase 3)
- 단지서버 연동, 서버 여러 대, 운영 장애의 재현
