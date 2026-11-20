# Step 1 Part C — 부하 시나리오 완성과 첫 측정 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 실제 로그인·조회·예약·취소 요청으로 1,500명 규모의 부하를 걸고, 결과를 정합성 검증과 함께 한 명령으로 측정해 보고서로 남긴다. 현재 구성(L1, MySQL만으로 판정)의 첫 측정 보고서를 만든다.

**Architecture:** 부하 시나리오(`shared/loadtest/scenarios/rush.js`)가 세 흐름(평소 트래픽, 조회, 예약)을 함께 돌리고, 가상 사용자가 받은 모든 예약·취소 응답을 한 줄씩 기록한다. 검증 도구가 그 기록을 DB와 양방향으로 대조한다("성공을 응답했는데 없다", "거절을 응답했는데 있다"). 보고서는 부하 발생기의 수치, 사용자 관점의 수치, 서버 지표(Prometheus), 정합성 결과를 한 문서로 묶는다.

**Tech Stack:** k6(JavaScript), Rust(verifier, api), sqlx, Prometheus HTTP API, bash + jq, Docker Compose, GNU Make.

**Spec:** [PLAN.md](../../../PLAN.md)(개정 2) 4장(부하 모델), 8장(공통 통과 기준), 9장(테스트와 측정). [phase1/notes/PLAN.md](../PLAN.md) 3장(규모와 부하), 7장(측정), 9장의 "C 부하 시나리오 완성", 12장(넘긴 항목). 작업 지침은 [CLAUDE.md](../../../CLAUDE.md).

## 확인을 받는 지점 (CLAUDE.md "작업 방식")

이 계획을 실행하는 동안 다음은 **실행 직전에 사용자의 확인을 받는다.** 계획의 승인은 이 작업들의 승인이 아니다.

| 지점 | 무엇을 확인받는가 |
|---|---|
| 각 Task의 마지막 "커밋" 단계 | 변경 파일 목록과 커밋 메시지. 사용자가 직접 커밋해도 된다 |
| Task 4의 작은 규모 실행 | 가상 데이터를 지우고 다시 만든다(`make measure`가 매번 초기화한다) |
| Task 6의 측정 실행 전체 | 측정 한 번마다 가상 데이터를 지우고 다시 만든다. 실행 목록을 보여 주고 한 번 확인받는다 |
| Task 6의 DB 저장 위치 비교 | Docker 볼륨을 하나 만들고, 비교가 끝나면 지운다 |

`git push`는 하지 않는다. 명령만 안내한다.

## Global Constraints

- 전부 Docker 안에서 실행한다. 호스트에는 Docker, make, git만 필요하다.
- 부하 시나리오와 보고서 스크립트는 `shared/`에 둔다. 모든 phase가 같은 잣대로 재기 위해서다. phase 1의 API에만 맞는 가정을 넣을 때는 주석으로 표시한다.
- 부하 테스트는 세 흐름을 함께 돌린다(평소 트래픽, 조회, 예약). 흐름을 끄는 것은 비교 실험용 설정으로만 한다.
- 부하 모델의 모든 비율은 설정값이고 `[가정]`이다. 기본값은 [phase1/notes/PLAN.md](../PLAN.md) 3장의 표와 같다.
- 예약의 첫 요청은 서버의 응답 속도와 무관하게 정해진 시각에 보낸다. 예정 시각과 실제 전송 시각의 차이를 기록하고, 차이가 크면 그 실행은 **무효**다.
- 같은 초깃값(`SEED`)이면 같은 사용자가 같은 반을 같은 시각에 시도한다.
- 클라이언트는 작업마다 새 멱등 키를 쓰고, 같은 작업을 다시 보낼 때만 같은 키를 쓴다.
- 측정은 판정이 아니라 관찰이다. 응답 시간이 느리다고 실행을 실패로 처리하지 않는다. 실패로 처리하는 것은 **정합성 위반**과 **무효인 실행**(부하 발생기가 밀림, 로그인 실패, 기록 누락)뿐이다.
- 정합성이 깨진 실행의 성능 수치는 보고서에 "무효"로 표시한다.
- 보고서에는 실행 조건을 적는다: 규모, 설정, 커밋, 구성(L1), Docker에 할당된 CPU·메모리, 부하 발생기와 시스템이 같은 장비인지, DB 데이터의 저장 위치(프로젝트 폴더 또는 Docker 볼륨), 이미지 버전.
- 이 Part에서는 판정 로직, 문지기, 캐시, 연결 풀 구성을 바꾸지 않는다. 구성은 L1 그대로다.
- Rust: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` 통과. 고정 쿼리는 sqlx 매크로로 쓰고 `make sqlx-prepare`로 `.sqlx/`를 갱신한다.
- 주석·문서는 한국어, 식별자는 영어.

## Review Focus

1. **부하 발생기가 밀린 실행이 유효한 결과로 보고됨** — 전송 지연 p99가 기준(200ms)을 넘거나 누락된 요청이 있으면 보고서의 첫 줄이 "무효"이고 `make measure`가 0이 아닌 코드로 끝난다. (Task 5)
2. **일부 가상 사용자가 로그인에 실패해 부하가 조용히 줄어듦** — 로그인 실패가 한 건이라도 있으면 부하를 시작하지 않고 이유와 함께 멈춘다. (Task 4)
3. **이전 실행의 기록 파일이 남아 이번 결과와 섞임** — 측정을 시작할 때 이전 산출물을 지우고, 기록 파일이 없거나 비었거나 깨진 줄이 있으면 검증 도구가 "위반 없음"이 아니라 입력 오류로 끝난다. (Task 3, 5)
4. **거절을 응답받았는데 DB에는 확정으로 남음** — 검증 도구가 `unacknowledged_confirmation`으로 잡는다. (Task 3)
5. **정상적으로 취소한 예약이 "유실"로 잘못 잡힘**, 그리고 취소 후 다시 예약한 경우 — 기록을 사용자별 순서대로 접어서 마지막 상태로 대조한다. (Task 3)
6. **결과를 모르는 요청(시간 초과, `UNKNOWN`, 5xx)** — 위반으로도 정상으로도 세지 않고 "미확정"으로 따로 보고하며, 같은 키로 한 번 다시 보낸다. (Task 3, 4)

## File Structure

```
shared/loadtest/
├── lib/
│   ├── arrival.js           # (기존) 도착 모델, 시계 보정
│   ├── random.js            # 초깃값이 있는 난수, 인기 쏠림(Zipf) 추출
│   └── client.js            # API 호출과 응답 기록
├── scenarios/
│   ├── smoke.js             # (기존) 빈 요청으로 환경 확인
│   ├── selftest.js          # 난수·분포·도착 모델의 자체 검사 (HTTP 없음)
│   └── rush.js              # 오픈 폭주 시나리오
shared/scripts/
├── report.sh                # (수정) 사용자 지표, 서버 지표, 유효성
├── server-metrics.sh        # Prometheus에서 서버 지표를 읽어 JSON으로
└── summary.sh               # 여러 실행의 중앙값 표
phase1/
├── Makefile                 # (수정) loadtest-selftest, measure, summary
├── docker-compose.yml       # (수정) 이미지 버전 고정
├── docker-compose.volume.yml  # DB를 Docker 볼륨에 두는 비교 실험용
├── backend/rust-axum/crates/
│   ├── api/src/db.rs        # 연결을 얻으며 기다린 시간을 기록하는 도우미
│   ├── api/src/handlers/*   # (수정) 도우미 사용
│   ├── api/src/routes.rs    # (수정) 메서드 라벨
│   ├── verifier/src/events.rs   # 응답 기록 읽기와 접기
│   ├── verifier/src/checks.rs   # (수정) 기록 대조 검사, 일관된 시점
│   └── verifier/src/main.rs     # (수정) --events, 종료 코드
└── notes/reports/            # l1-1500 보고서와 요약
```

---

### Task 1: 부하 발생기의 기반 (버전 고정, 난수, 자체 검사)

**Files:**
- Create: `shared/loadtest/lib/random.js`, `shared/loadtest/scenarios/selftest.js`
- Modify: `phase1/docker-compose.yml`, `phase1/Makefile`

**Interfaces:**
- Produces:
  - `random.js`:
    - `export function rng(seed)` — 초깃값으로 만든 난수 함수(`() => [0, 1)`). 알고리즘은 mulberry32.
    - `export function userRng(seed, userIndex, salt)` — 사용자별로 독립된 난수 함수. `salt`는 용도 구분용 정수(도착 시각 1, 희망 반 2, 행동 3).
    - `export function zipfSampler(n, exponent)` — `(rand) => 0..n-1`. 순위 k의 가중치는 `1 / (k+1)^exponent`.
    - `export function pickDistinct(sampler, rand, count)` — 서로 다른 순위 `count`개를 뽑는다(같은 것이 나오면 다시 뽑는다).
  - `selftest.js`: HTTP 요청 없이 `setup()`에서 검사하고, 실패하면 `throw`한다. 기본 함수는 아무 일도 하지 않는다(`vus: 1, iterations: 1`).
  - Make 대상 `loadtest-selftest` = `$(DC) run --rm $(TTY) k6 run /loadtest/scenarios/selftest.js`.
  - 이미지 버전 고정: `grafana/k6`, `prom/prometheus`, `grafana/grafana`, `prom/mysqld-exporter`를 **지금 이 컴퓨터에 받아져 있는 버전**으로 고정한다. 버전은 Step 1에서 조회한다.

- [ ] **Step 1: 지금 쓰는 이미지 버전 조회.** Run: `docker image inspect grafana/k6 prom/prometheus grafana/grafana prom/mysqld-exporter --format '{{index .RepoTags 0}} {{index .Config.Labels "org.opencontainers.image.version"}}'` — 버전 라벨이 없으면 각 컨테이너에서 `--version`을 실행해 읽는다. 읽은 버전의 태그가 실제로 있는지 `docker manifest inspect <이미지>:<버전>`으로 확인한다.
- [ ] **Step 2: `docker-compose.yml`의 네 이미지에 버전 태그를 적는다.** Run: `make up` — Expected: 네 서비스가 고정한 태그로 뜬다(`docker compose ps --format '{{.Image}}'`).
- [ ] **Step 3: 실패하는 자체 검사 작성** (`selftest.js`의 `setup()`):
  - 같은 초깃값의 `rng(42)` 두 개가 처음 1,000개 값이 모두 같다. `rng(43)`은 다르다.
  - `userRng(42, 7, 1)`과 `userRng(42, 7, 2)`의 첫 값이 다르고, `userRng(42, 7, 1)`을 두 번 만들면 같다.
  - `zipfSampler(50, 1.0)`로 100,000번 뽑았을 때: 1위의 비율이 0.21~0.24(이론값 약 0.222), 상위 5개의 합이 0.48~0.54(약 0.508), 모든 값이 0..49.
  - `pickDistinct(…, 3)`이 1,000번 모두 서로 다른 값 3개를 돌려준다.
  - 기존 `arrivalDelayMs`: 100,000번 중 1초 미만 비율 0.69~0.71, 최댓값 < 11,000.
- [ ] **Step 4: 실패 확인.** Run: `make loadtest-selftest` — Expected: `random.js`가 없어 실패.
- [ ] **Step 5: `random.js` 구현.**
- [ ] **Step 6: 통과 확인.** Run: `make loadtest-selftest` — Expected: 종료 코드 0, 마지막 줄 `selftest 통과`.
- [ ] **Step 7: 커밋 (사용자 확인 후)** — `feat(loadtest): 이미지 버전 고정, 초깃값이 있는 난수와 자체 검사`

### Task 2: API 지표 보강

**Files:**
- Create: `phase1/backend/rust-axum/crates/api/src/db.rs`
- Modify: `api/src/lib.rs`, `api/src/handlers/{mod.rs, catalog.rs, reservations.rs, background.rs, admin.rs}`, `api/src/auth.rs`, `api/src/routes.rs`, `api/tests/{http_catalog.rs, http.rs}`

**Interfaces:**
- Produces:
  - `pub async fn db::acquire(state: &AppState) -> Result<PoolConnection<MySql>, ApiError>` — 연결을 얻고, 기다린 시간을 `db_pool_acquire_duration_seconds{pool="default"}`에 기록한다. 얻지 못하면 `ApiError::Busy`.
  - 조회·평소 기능·관리 기능·로그인의 모든 쿼리는 `&state.pool` 대신 이 연결로 실행한다. 판정(`judge`)은 이미 기록하므로 바꾸지 않는다.
  - 지표의 `method` 라벨: `GET`, `POST`, `PUT`, `DELETE`, `OPTIONS`만 그대로 쓰고 나머지는 `other`. 일치하는 경로가 없는 요청은 지금처럼 `other`.

- [ ] **Step 1: 실패하는 테스트 작성**:
  - `http_catalog.rs`의 `read_paths_record_pool_wait`: `/api/v1/rounds/1/availability`를 3번 호출한 뒤 `/metrics`의 `db_pool_acquire_duration_seconds_count{pool="default"}` 값이 3 이상이다(지금은 0).
  - `http.rs`의 `unusual_method_on_a_known_route_uses_other`: `PROPFIND /healthz` 뒤 `/metrics`에 `PROPFIND`가 없고 `method="other",route="/healthz"`가 있다.
- [ ] **Step 2: 실패 확인.** Run: `cargo test -p api --test http_catalog --test http` — Expected: 새 테스트 2개 FAIL.
- [ ] **Step 3: 구현.**
- [ ] **Step 4: 통과 확인.** Run: `make sqlx-prepare && make lint && make test` — Expected: 전체 통과, 경고 0.
- [ ] **Step 5: 커밋 (사용자 확인 후)** — `feat(api): 조회 경로의 연결 대기 시간 지표와 메서드 라벨 제한`

### Task 3: 검증 도구 — 응답 기록 대조

**Files:**
- Create: `verifier/src/events.rs`, `verifier/tests/events.rs`
- Modify: `verifier/src/{lib.rs, checks.rs, report.rs, main.rs}`, `verifier/tests/checks.rs`

**Interfaces:**
- Produces:
  - 응답 기록 파일(JSONL). 한 줄이 응답 하나다. `{"evt"`로 시작하지 않는 줄은 무시한다(부하 발생기의 다른 출력).
    ```json
    {"evt":"reserve","user_id":12,"class_id":3,"idem_key":"…","code":"CONFIRMED","status":201,"reservation_id":77,"seq":1,"t_ms":1794990000000,"dur_ms":12}
    {"evt":"cancel","user_id":12,"class_id":3,"idem_key":"…","code":"CANCELLED","status":200,"reservation_id":77,"seq":2,"t_ms":…,"dur_ms":…}
    ```
    - `code`: 서버 응답의 `code`. 응답을 받지 못했으면 `TIMEOUT` 또는 `NETWORK`(이때 `status`는 0).
    - `seq`: 사용자별로 1씩 증가하는 번호. 한 사용자의 요청은 이 순서대로 일어났다.
  - `events.rs`:
    - `pub struct ClientEvent { evt, user_id, class_id, idem_key, code, status, reservation_id: Option<u64>, seq, t_ms, dur_ms }`
    - `pub enum PairState { Confirmed, NotConfirmed, Uncertain }`
    - `pub struct ClientView { pub pairs: HashMap<(u64, u64), PairState>, pub confirmed_keys: Vec<(u64, u64, String)>, pub users: HashSet<u64>, pub by_code: BTreeMap<String, u64>, pub requests: u64 }`
    - `pub fn read_events(path: &Path) -> Result<Vec<ClientEvent>, VerifyError>` — 파일 없음·기록 0건·깨진 줄(`{"evt"`로 시작하는데 해석 불가)은 각각 오류.
    - `pub fn fold(events: &[ClientEvent]) -> ClientView` — (사용자, 반)별로 `seq` 순서대로 접는다.
  - 접는 규칙:
    - `reserve` + `CONFIRMED` → `Confirmed`. 그 멱등 키를 `confirmed_keys`에 넣는다.
    - `cancel` + `CANCELLED` → `NotConfirmed`.
    - 업무상 거절(`SOLD_OUT`, `DUPLICATE`, `LIMIT_EXCEEDED`, `TIME_CONFLICT`, `NOT_OPEN`, `CLOSED`), `BUSY`, 그 밖의 4xx → 상태를 바꾸지 않는다(처음이면 `NotConfirmed`).
    - `UNKNOWN`, `TIMEOUT`, `NETWORK`, 그 밖의 5xx → `Uncertain`. 이후 같은 쌍에서 확실한 응답(`CONFIRMED`, `CANCELLED`, `DUPLICATE`)을 받으면 그에 따라 다시 정해진다(`DUPLICATE`는 `Confirmed`).
  - 검사(`check` 값) — `--events`를 준 경우에만 실행:
    - `lost_confirmation`: 클라이언트가 `Confirmed`인 쌍이 DB에서 `CONFIRMED`가 아니다.
    - `unacknowledged_confirmation`: 기록에 등장한 사용자의 DB 확정 예약 중, 클라이언트가 `NotConfirmed`이거나 그 반을 시도한 기록이 아예 없는 것.
    - `missing_event_for_request`: `confirmed_keys`의 (사용자, 반, 멱등 키)에 해당하는 `CONFIRMED` 이벤트가 `reservation_events`에 없다.
    - `Uncertain`인 쌍은 위반으로 세지 않는다.
  - `Report`에 추가: `client: Option<ClientSummary { requests, users, users_confirmed, by_code, uncertain_pairs }>`. 기존 `client_successes` 필드는 지운다.
  - `run_checks(pool, events: Option<&Path>)` — 모든 검사를 **한 연결의 한 일관된 시점**(`START TRANSACTION WITH CONSISTENT SNAPSHOT`)에서 실행한다.
  - CLI: `--successes`를 없애고 `--events <path>`로 바꾼다. 종료 코드: 위반 없음 0, 위반 있음 2, 입력·DB·**사용법** 오류 1(지금은 사용법 오류가 2다).

- [ ] **Step 1: 실패하는 테스트 작성**
  - `tests/events.rs` (DB 불필요, 접는 규칙):
    - `confirmed_then_cancelled_is_not_confirmed`
    - `cancel_then_reserve_again_is_confirmed`
    - `timeout_makes_the_pair_uncertain`, `duplicate_after_timeout_resolves_to_confirmed`
    - `rejections_do_not_change_a_confirmed_pair` (확정 뒤 같은 반에 `DUPLICATE`·`SOLD_OUT`이 와도 `Confirmed`)
    - `events_are_folded_by_seq_not_file_order` (줄 순서를 뒤섞어도 결과가 같다)
    - `non_event_lines_are_ignored`, `missing_empty_and_malformed_files_are_errors`(없음, 기록 0건, `{"evt": 깨짐` 각각)
  - `tests/checks.rs` (기존 `detects_lost_confirmation` 등 성공 파일 테스트를 새 형식으로 고친다):
    - `detects_lost_confirmation`: 기록은 확정, DB에는 행이 없다.
    - `cancelled_by_client_is_not_lost`: 기록이 확정 → 취소, DB는 `CANCELLED` → 위반 없음.
    - `detects_unacknowledged_confirmation`: 기록은 `SOLD_OUT`뿐인데 DB는 `CONFIRMED`.
    - `confirmation_for_a_class_the_user_never_tried_is_unacknowledged`
    - `uncertain_pair_is_not_a_violation_either_way`: 기록이 `TIMEOUT`이면 DB가 확정이든 아니든 위반 없음, `uncertain_pairs == 1`.
    - `detects_missing_event_for_request`: 기록의 멱등 키와 다른 키로 이벤트가 있다.
    - `users_without_events_are_not_checked`: 기록에 없는 사용자의 DB 확정은 `unacknowledged_confirmation`이 아니다.
    - `summary_counts_requests_and_codes`
- [ ] **Step 2: 실패 확인.** Run: `cargo test -p verifier` — Expected: 컴파일 실패.
- [ ] **Step 3: 구현.** 기록은 임시 테이블 두 개(쌍의 상태, 확정 키)에 넣고 조인으로 계산한다. 종료 코드는 `Args::try_parse()`로 사용법 오류를 직접 처리해 1로 맞춘다(`--help`와 `--version`은 0).
- [ ] **Step 4: 통과 확인.** Run: `make sqlx-prepare && make lint && make test` — Expected: 전체 통과. 이어서 종료 코드를 확인한다. make는 명령이 실패하면 원래 코드와 상관없이 2로 끝나므로, `make shell` 안에서 직접 실행한다: `cargo run -q -p verifier -- --no-such-flag; echo $?` — Expected: `1`, 위반 목록 JSON은 출력되지 않는다. `cargo run -q -p verifier -- --help; echo $?` — Expected: `0`.
- [ ] **Step 5: 커밋 (사용자 확인 후)** — `feat(verifier): 응답 기록을 DB와 양방향으로 대조`

### Task 4: 오픈 폭주 시나리오

**Files:**
- Create: `shared/loadtest/lib/client.js`, `shared/loadtest/scenarios/rush.js`
- Modify: `phase1/Makefile`

**Interfaces:**
- Consumes: Task 1의 `random.js`, 기존 `arrival.js`, phase 1의 API(로그인, 회차, 반 목록, 잔여석, 예약, 취소, 평소 기능, 관리 기능).
- Produces:
  - 환경 변수(모두 `[가정]`, 기본값은 phase1/notes/PLAN.md 3장):

    | 변수 | 기본값 | 뜻 |
    |---|---|---|
    | `USERS` | 1500 | 동시 접속자 |
    | `COMPLEXES` | 1 | 단지 수 |
    | `USERS_PER_COMPLEX` | 3500 | 가상 데이터의 단지당 계정 수 |
    | `SEED` | 42 | 난수 초깃값 |
    | `OPEN_IN_SEC` | 30 | 부하 시작부터 오픈까지(이 동안 조회와 평소 트래픽만 있다) |
    | `BG_RPS` | 50 | 평소 트래픽 초당 요청 수 |
    | `BROWSE_INTERVAL_SEC` | 5 | 접속자 한 명의 잔여석 조회 간격 |
    | `WISHES` | 3 | 희망 반 수 |
    | `ZIPF` | 1.0 | 인기 쏠림 지수 |
    | `DOUBLE_CLICK_RATIO` | 0.08 | 같은 요청을 겹쳐 보내는 사용자 비율 |
    | `SLOW_MS` / `SLOW_RETRY_RATIO` | 3000 / 0.3 | 응답이 이보다 느리면 이 비율의 사용자가 새 키로 다시 누른다 |
    | `CANCEL_AFTER_SEC` / `CANCEL_RATIO` | 30 / 0.05 | 오픈 이 시간 뒤에 확정자 중 이 비율이 취소 |
    | `REGRAB_SEC` | 15 | 취소 뒤 빈자리를 다시 노리는 시간 |
    | `BROWSE` / `RESERVE` / `BACKGROUND` | on | 흐름을 끄는 비교 실험용 |
    | `REQUEST_TIMEOUT_MS` | 10000 | 요청 시간 제한 |

  - 실행 순서:
    1. `setup()`: 자체 검사 → 시계 보정 → 관리자(`c{단지}_u1`) 로그인 → 회차와 반 목록 조회 → 참여 사용자 `USERS`명과 평소 트래픽용 사용자 50명 로그인(계정 2번부터 차례로, 50개씩 묶어서) → **로그인 실패가 하나라도 있으면 `throw`** → 관리 기능으로 오픈 시각을 "지금(서버 시각) + `OPEN_IN_SEC`", 마감을 1시간 뒤로 설정 → 토큰, 사용자 ID, 반 목록, 오픈 시각을 돌려준다. `setupTimeout`은 300초.
    2. `background` 흐름: 초당 `BG_RPS`건. 공지 60%, 내 정보 30%, 방문 기록 10%. 요청마다 오픈 기준의 구간 태그 `period`(`pre`: 오픈 전, `rush`: 오픈 후 15초, `post`: 그 뒤)를 붙인다.
    3. `browse` 흐름: 초당 `USERS / BROWSE_INTERVAL_SEC`건. 잔여석 묶음 조회 90%, 반 목록 10%.
    4. `reserve` 흐름: 사용자마다 한 번 실행한다.
       - 희망 반 `WISHES`개를 인기 쏠림으로 서로 다르게 뽑는다(사용자별 난수).
       - 자기 도착 시각(오픈 + 도착 지연)까지 기다린 뒤, 희망 순서대로 예약한다. **확정되면 멈춘다.**
       - `DOUBLE_CLICK_RATIO`에 해당하는 사용자는 첫 요청을 같은 키로 두 번 겹쳐 보낸다.
       - `BUSY`: 응답의 `Retry-After`(없으면 1초)에 0~1초를 더해 기다린 뒤 **새 키로** 같은 반을 다시 시도한다. 최대 2회.
       - `UNKNOWN`·시간 초과·네트워크 오류: **같은 키로** 한 번 다시 보낸다.
       - 응답이 `SLOW_MS`보다 느렸고 확정이 아니면, `SLOW_RETRY_RATIO`의 확률로 새 키로 한 번 다시 누른다.
       - 오픈 `CANCEL_AFTER_SEC` 뒤: 확정자 중 `CANCEL_RATIO`가 취소한다.
       - 그 뒤 `REGRAB_SEC` 동안: 확정이 없는 사용자는 5초마다 잔여석을 보고, 희망 반에 자리가 있으면 한 번 시도한다.
  - `client.js`:
    - `export function api(baseUrl)` — `login`, `currentRound`, `classes`, `availability`, `reserve`, `cancel`, `notices`, `me`, `visit`, `setSchedule`. 요청마다 `X-Traffic-Kind` 헤더와 `traffic` 태그를 붙인다.
    - `export function record(event)` — 응답 기록 한 줄을 `console.log(JSON.stringify(event))`로 내보낸다.
    - `export function newKey(userIndex, n)` — 실행 안에서 유일하고 서버 형식(1~64자, 영숫자·`-`·`_`)에 맞는 멱등 키. 초깃값과 사용자 순번에서 만들어 같은 초깃값이면 같은 키가 나온다. 실행마다 달라야 하므로 `setup()`이 만든 실행 ID를 앞에 붙인다.
  - 응답 기록 파일: k6를 `--log-format raw --console-output /loadtest/out/events.jsonl`로 실행해 `console.log` 출력만 파일로 받는다.
  - 부하 발생기 지표:
    - `send_lag_ms`(Trend): 예약 첫 요청의 예정 시각과 실제 전송 시각의 차이.
    - `time_to_final_ms`(Trend): 오픈부터 그 사용자의 마지막 결과(확정, 또는 희망 반을 모두 실패)까지.
    - `user_confirmed`(Rate): 확정을 얻은 사용자 비율.
    - `reserve_code`(Counter, 태그 `code`): 예약 응답 종류별 건수.
    - `login_ms`(Trend): 로그인 한 건의 시간.
  - 임계값은 실행의 유효성만 본다: `send_lag_ms: ['p(99)<200']`, `dropped_iterations: ['count==0']`, `checks{check:login}: ['rate==1']`.
  - `handleSummary`: `/loadtest/out/summary.json`에 전체 지표를, 표준 출력에 요약 몇 줄을 쓴다(`smoke.js`와 같은 방식).
  - Make: `loadtest`가 `SCENARIO_JS=rush.js`일 때 위 두 옵션을 붙이고, 환경 변수를 모두 넘긴다.

- [ ] **Step 1: 기록 방식 확인.** `console.log('{"evt":"probe"}')` 한 줄만 있는 임시 스크립트를 `--log-format raw --console-output /loadtest/out/probe.jsonl`로 실행한다. Expected: 파일의 내용이 정확히 `{"evt":"probe"}` 한 줄이다. **다르면**(앞에 시각·수준이 붙거나 따옴표가 이스케이프되면) `record()`가 한 줄을 `EVT<탭>` 접두어와 함께 내보내고, Make 대상이 `grep`과 `cut`으로 JSON만 골라 `events.jsonl`을 만들도록 한다. 어느 쪽을 썼는지 `client.js`의 주석에 적는다. 임시 스크립트는 지운다.
- [ ] **Step 2: `client.js`와 `rush.js` 작성.**
- [ ] **Step 3: 로그인 실패 시 멈추는지 확인.** Run: `make loadtest SCENARIO_JS=rush.js USERS=20 USERS_PER_COMPLEX=10` — Expected: 계정 수를 넘는다는 메시지로 시작 전에 멈춘다. 이어서 가상 데이터가 없는 DB에서 실행 — Expected: 로그인 실패 메시지로 멈추고 예약 요청은 0건.
- [ ] **Step 4: 작은 규모로 끝까지 실행 (사용자 확인 후 — 가상 데이터를 다시 만든다).** 계정 200개짜리 단지(`scenarios/phase1_dev.toml`)에서 `USERS=100 OPEN_IN_SEC=10 CANCEL_AFTER_SEC=15 REGRAB_SEC=10`으로 실행한다. Expected:
  - `events.jsonl`에 `reserve` 기록이 100건 이상, `cancel` 기록이 1건 이상.
  - `make verify VERIFY_ARGS="--events /workspace/phase1/out/events.jsonl"` → 위반 0건, `client.users == 100`.
  - `user_confirmed`가 0보다 크고 1 이하, `send_lag_ms` p99 < 200.
- [ ] **Step 5: 재현성 확인.** 같은 `SEED`로 두 번 실행해, 사용자별 "첫 번째로 시도한 반"의 목록이 같은지 비교한다(`jq`로 `seq == 1`인 기록의 `user_id, class_id`를 뽑아 정렬한 뒤 `diff`). Expected: 차이 없음. `SEED=43`은 다르다.
- [ ] **Step 6: 커밋 (사용자 확인 후)** — `feat(loadtest): 오픈 폭주 시나리오와 응답 기록`

### Task 5: 측정 명령과 보고서

**Files:**
- Create: `shared/scripts/server-metrics.sh`, `shared/scripts/summary.sh`
- Modify: `shared/scripts/report.sh`, `phase1/Makefile`

**Interfaces:**
- Consumes: `out/summary.json`(k6), `out/events.jsonl`, `out/verify.json`(Task 3), Prometheus.
- Produces:
  - `make measure NAME=<이름> [USERS=… 그 밖의 설정]` — 한 번의 측정:
    1. 이전 산출물(`out/summary.json`, `events.jsonl`, `verify.json`, `server.json`)을 지운다.
    2. 가상 데이터를 다시 만든다(`seed --reset`). **실행할 때마다 DB의 가상 데이터가 지워진다.**
    3. 예약 API를 **다시 시작**한다(이전 실행의 지표와 연결 상태가 섞이지 않게).
    4. `rush.js`를 돌린다.
    5. 정합성 검증(`--events`, `--out`).
    6. 서버 지표를 읽는다(`server-metrics.sh`).
    7. 보고서를 쓴다(`notes/reports/<이름>.md`)와 수치 파일(`out/runs/<이름>.json`).
    8. API를 내린다. 어느 단계가 실패해도 보고서는 쓰고, 0이 아닌 코드로 끝난다.
    - make를 거치면 검증 도구의 종료 코드 1(오류)과 2(위반)를 구별할 수 없다. 그래서 `measure`는 종료 코드가 아니라 `verify.json`의 유무와 내용으로 "검증하지 못함"과 "위반 있음"을 구별해 보고서에 적는다.
  - `server-metrics.sh <시작 시각 초> <끝 시각 초>` → `out/server.json`. Prometheus(`http://prometheus:9090`)에 다음을 묻는다. 값을 읽지 못하면 `null`로 둔다.

    | 이름 | 질의 |
    |---|---|
    | `pool_acquire_p99_s` | `histogram_quantile(0.99, sum by (le) (rate(db_pool_acquire_duration_seconds_bucket[5s])))`의 구간 최댓값 |
    | `http_p99_s_by_traffic` | `histogram_quantile(0.99, sum by (le, traffic) (rate(http_request_duration_seconds_bucket[5s])))`의 구간 최댓값 |
    | `outcomes` | `sum by (op, outcome) (increase(reservation_outcomes_total[<구간>]))` |
    | `mysql_threads_connected_max` | `max_over_time(mysql_global_status_threads_connected[<구간>])` |
    | `mysql_threads_running_max` | `max_over_time(mysql_global_status_threads_running[<구간>])` |
    | `innodb_row_lock_waits` | `increase(mysql_global_status_innodb_row_lock_waits[<구간>])` |
    | `innodb_row_lock_time_ms` | `increase(mysql_global_status_innodb_row_lock_time[<구간>])` |
    | `queries` | `increase(mysql_global_status_queries[<구간>])` |

  - 보고서의 구성(위에서부터):
    1. **결과 한 줄**: `유효 / 무효(이유)` 그리고 `정합성 통과 / 위반 N건`.
    2. 실행 조건: 이름, 시각, 커밋, 구성(`L1`), 규모와 모든 설정값, 초깃값, Docker 자원, 같은 장비 여부, DB 데이터 위치(`MYSQL_DATA_KIND`: `프로젝트 폴더` 또는 `Docker 볼륨`), 이미지 버전.
    3. 사용자 관점: 확정을 얻은 사용자 비율, 오픈부터 최종 결과까지 p50·p95·p99, 예약 응답 종류별 건수와 비율, 미확정(결과를 모르는) 요청 수.
    4. 요청 관점: 흐름별(`background`, `browse`, `reserve`) 요청 수와 p50·p95·p99, 실패율.
    5. 평소 서비스: `background`의 구간별(`pre`, `rush`, `post`) p99와 오류율, 그리고 `rush` p99 ÷ `pre` p99.
    6. 서버: 위 표의 값.
    7. 부하 발생기: 전송 지연 p99, 누락된 요청, 로그인 시간.
    8. 정합성: 확정 수, 검사별 위반, 클라이언트 요약.
    9. 관찰: 사람이 적는 칸(비워 둔다).
  - "유효"의 조건: 전송 지연 p99 < 200ms, 누락 0건, 로그인 전원 성공, 세 산출물이 모두 있다.
  - `make summary NAMES="a b c" OUT=<이름>` — `out/runs/*.json`을 읽어 지표별 중앙값·최솟값·최댓값 표를 `notes/reports/<이름>.md`에 쓴다. 무효이거나 정합성이 깨진 실행은 표에서 빼고 따로 적는다.

- [ ] **Step 1: 실패 경로부터 확인할 준비.** `report.sh`가 산출물이 없을 때 "무효(…없음)"를 쓰는 기존 동작을 새 구성에서도 유지한다. 테스트용으로 `out/`에 일부 파일만 두고 `report.sh`를 실행하는 방법을 정한다(스크립트의 입력 폴더를 환경 변수 `RUN_DIR`로 받을 수 있게 한다).
- [ ] **Step 2: 스크립트 작성.** `report.sh`, `server-metrics.sh`, `summary.sh`, Make 대상 `measure`, `summary`.
- [ ] **Step 3: 무효 판정 확인.** 준비한 가짜 산출물로: (가) `send_lag_ms` p99가 500인 `summary.json` → 보고서 첫 줄 "무효(부하 발생기가 밀림)", 종료 코드 0 아님. (나) `events.jsonl` 없음 → "무효(응답 기록 없음)". (다) `verify.json`에 위반 1건 → "정합성 위반 1건", 성능 표에 "무효" 표시.
- [ ] **Step 4: 작은 규모로 끝까지 (사용자 확인 후 — 가상 데이터를 다시 만든다).** Run: `make measure NAME=trial USERS=100 SCENARIO=scenarios/phase1_dev.toml OPEN_IN_SEC=10 CANCEL_AFTER_SEC=15 REGRAB_SEC=10` — Expected: 종료 코드 0, `notes/reports/trial.md`의 첫 줄이 "유효, 정합성 통과", 서버 표의 값이 `null`이 아니다, `out/runs/trial.json` 생성. 확인 후 `trial` 보고서는 지운다(사용자 확인).
- [ ] **Step 5: 요약 확인.** 같은 설정으로 `trial-1`, `trial-2`를 만들고 `make summary NAMES="trial-1 trial-2" OUT=trial-summary` — Expected: 두 실행의 값과 중앙값이 표에 있다. 확인 후 지운다(사용자 확인).
- [ ] **Step 6: 커밋 (사용자 확인 후)** — `feat: 한 명령 측정과 보고서(사용자·서버 지표, 유효성)`

### Task 6: 첫 측정 — L1, 1,500명

**Files:**
- Create: `phase1/docker-compose.volume.yml`, `phase1/notes/reports/l1-1500-*.md`, `phase1/notes/reports/l1-1500.md`(요약과 관찰)
- Modify: `phase1/Makefile`

**Interfaces:**
- Consumes: Task 5의 `make measure`, `make summary`.
- Produces:
  - `docker-compose.volume.yml`: MySQL의 데이터 위치를 Docker 볼륨(`mysql-bench`)으로 바꾸는 덮어쓰기 파일. `make … DATA=volume`일 때만 함께 쓴다. 보고서의 `MYSQL_DATA_KIND`가 `Docker 볼륨`으로 기록된다.
  - 측정 목록(가상 데이터: `scenarios/phase1_base.toml`, 계정 3,500개, 50반, 750석):

    | 이름 | 설정 | 횟수 | 목적 |
    |---|---|---|---|
    | `l1-1500-{1,2,3}` | 기본값 | 3 | 기준 |
    | `l1-1500-nobrowse-{1,2,3}` | `BROWSE=off` | 3 | 조회가 예약에 주는 영향 |
    | `l1-1500-noreserve-{1,2,3}` | `RESERVE=off` | 3 | 예약이 없을 때의 조회·평소 트래픽 |
    | `l1-1500-volume-{1,2,3}` | `DATA=volume` | 3 | DB를 프로젝트 폴더에 둔 것의 영향 |

- [ ] **Step 1: 실행 전 확인 (사용자).** 위 목록과 "측정 12번, 번마다 가상 데이터를 다시 만든다, 볼륨 하나를 만들었다가 지운다, 예상 소요 시간"을 보여 주고 확인받는다.
- [ ] **Step 2: 기준 측정 3회와 요약.** Expected: 세 번 모두 "유효, 정합성 통과". 무효가 나오면 원인(부하 발생기 자원, 규모)을 기록하고, 규모나 설정을 바꾸기 전에 사용자에게 알린다.
- [ ] **Step 3: 비교 측정 9회와 요약.**
- [ ] **Step 4: 관찰 기록** (`l1-1500.md`). 숫자로 답할 것:
  - 1,500명에서 L1은 어떻게 동작했는가: 확정 비율, 최종 결과까지의 시간, 응답 종류의 분포.
  - 어디에서 기다렸는가: 연결 대기, 행 잠금 대기, 실행 중인 MySQL 스레드.
  - 평소 트래픽은 폭주 동안 얼마나 느려졌는가.
  - 조회를 끄면 예약이 얼마나 달라지는가.
  - DB를 Docker 볼륨에 두면 얼마나 달라지는가. 차이가 크면 "이후 측정을 어느 쪽으로 할지"를 사용자에게 묻는다(결정은 사용자가 한다).
  - 거절할 때마다 드는 멱등 키 재확인의 비용: 거절 응답의 서버 측 p99와 `queries` 수.
  - 이 측정이 **말해 주지 않는 것**: 노트북의 Docker, 부하 발생기와 같은 장비, 가정인 부하 모델.
- [ ] **Step 5: 볼륨 정리 (사용자 확인 후).** 비교용 Docker 볼륨을 지운다.
- [ ] **Step 6: 커밋 (사용자 확인 후)** — `docs(phase1): L1 1,500명 첫 측정 보고서`

### Task 7: 마무리

**Files:**
- Modify: `CLAUDE.md`, `phase1/notes/PLAN.md`, `phase1/notes/plans/part-c-loadtest.md`(실행 중 바뀐 결정 기록)

- [ ] **Step 1: CLAUDE.md 갱신.** "현재 상태"를 `phase 1 Part C 완료, Part D 시작 전`으로. "명령" 표에 `make measure`, `make summary`, `make loadtest-selftest`를 추가하고, `make measure`가 가상 데이터를 지운다는 점을 "작업 방식"의 표에 넣는다.
- [ ] **Step 2: phase1/notes/PLAN.md 12장 정리.** 이번에 처리한 항목을 지운다: 검증 도구의 일관된 시점, 요청 ID 대조, 사용법 오류의 종료 코드, 이미지 버전 고정, 난수 초깃값, 조회 경로의 연결 대기 지표, 메서드 라벨, DB 저장 위치의 영향, 멱등 키 재확인 비용. 새로 넘기는 항목이 있으면 추가한다.
- [ ] **Step 3: 전체 확인.** Run: `make lint && make test && make web-lint && make web-test && make loadtest-selftest` — Expected: 모두 통과.
- [ ] **Step 4: 커밋 (사용자 확인 후)** — `docs: phase 1 Part C 마무리`

---

## Part C 완료 기준

- `make measure NAME=… USERS=1500` 한 명령으로 가상 데이터 → 부하 → 정합성 검증 → 서버 지표 → 보고서가 나온다.
- 부하가 실제 로그인·조회·예약·취소 요청이고, 세 흐름이 함께 돈다.
- 검증 도구가 응답 기록을 DB와 양방향으로 대조한다.
- L1, 1,500명의 유효한 측정 3회와 비교 측정, 관찰이 `phase1/notes/reports/`에 있다.

## 이 계획에 없는 것

- 현재 시스템을 닮은 기준선 L0과 장애 재현 (Part D)
- 조회 캐시, 연결 풀 분리, 동시 처리 상한 (Part E), Redis 입장 토큰 (Part F)
- 2,500명·5,000명·한계 탐색과 구성별 전체 비교표, 운영 시스템 권고 (Part G)
- 로그인 폭주 측정 (phase 2)

## 실행 결과와 계획에서 달라진 것 (2026-11-19)

Part C를 끝냈다. 결과는 [reports/l1-1500.md](../reports/l1-1500.md)에 있다. 실행하면서 계획과 달라진 것을 적는다.

| 항목 | 계획 | 실제 | 이유 |
|---|---|---|---|
| 최상위 단계 이름 | step1 | phase1 | 이 문서의 절차 번호(Step N)와 겹쳐 혼동됐다. 폴더, 변수(`PHASE`), 문서를 모두 바꿨다 |
| 구간 태그 이름 | `phase` | `period` | 최상위 단계 이름이 phase가 되면서 같은 단어가 두 뜻이 됐다 |
| 측정용 보고서 | `report.sh`를 고친다 | `measure-report.sh`를 따로 둔다 | `report.sh`는 `make smoke`가 쓰는 다른 지표 구성이다 |
| 로그인 확인 임계값 | `checks{check:login}` | 넣지 않았다 | 로그인 실패는 준비 단계에서 바로 멈춘다 |
| 요청 기록 방식 | 확인 후 결정 | `--log-format raw --console-output` | k6 2.4.0에서 JSON 줄이 그대로 남는다. 파일에 이어 쓰므로 실행 전에 지운다 |
| 일정 속도 흐름의 가상 사용자 | 20개, 50개를 미리 만든다 | 1초 치 요청만큼 미리 만든다 | 실행 중에 새로 만들면 요청이 누락된다(1,500명에서 조회 99건) |
| 서버가 센 판정 건수 | 구간의 증가분 | 끝 시점의 누적값 | Prometheus가 새로 생긴 지표의 첫 값을 증가분으로 세지 않아 폭주의 대부분이 빠졌다 |
| 무효 조건 | 전송 지연, 누락, 로그인, 산출물 | 참여자 수 불일치를 더했다 | 부하가 조용히 줄어드는 경우를 잡는다 |
| 사용자 지표 | 오픈부터 최종 결과까지 | 첫 요청부터의 대기 시간을 더하고, 자리를 잡은 사용자와 실패한 사용자를 나눴다 | 오픈 기준 시간에는 도착 시각(최대 11초)이 섞여 있다 |
| 취소한 사용자 | 정하지 않았다 | 빈자리를 다시 노리지 않는다 | 방금 취소한 사람이 자기 자리를 다시 잡으면 취소의 의미가 없다 |
| 접는 규칙 | 결과를 모르면 미확정 | 결과를 모르는 예약 요청은 이미 확정된 예약을 미확정으로 만들지 않는다. 취소도 같은 방식이다 | 다시 보낸 요청의 실패가 앞선 확정을 없애지 못한다 |
| 이미 적용된 마이그레이션 | 손대지 않는다 | `0001_init.sql`의 주석 한 줄을 고치고 DB를 초기화했다 | 단계 이름을 phase로 맞추기 위해서다(사용자 확인) |
| 측정 횟수 | 12번 | 12번을 두 묶음 | 첫 묶음 뒤 보고서의 오류 두 가지를 고치고 다시 쟀다. 보고서는 둘째 묶음의 것이다 |

넘긴 항목은 [phase1/notes/PLAN.md](../PLAN.md) 12장에 있다.
