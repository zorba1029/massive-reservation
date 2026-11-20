# Step 1 Part B — 예약 기능과 L1 Implementation Plan

> 이 문서는 완료된 작업의 기록이다. 경로는 작성 당시의 것이며(`backend/phase1/…`, `frontend/nextjs/…`, `infra/…`), 지금의 구조는 [CLAUDE.md](../../../CLAUDE.md)의 "저장소 구조"를 따른다.

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 화면에서 로그인하고, 강좌와 잔여석을 보고, 예약·취소할 수 있게 한다. 판정은 MySQL의 짧은 트랜잭션(구성 L1)이며, 마지막 한 자리 경쟁을 포함한 동시 실행 테스트가 불변 조건을 지키는 것을 보인다.

**Architecture:** Part A의 API 뼈대(`backend/phase1/rust-axum/crates/api`)에 인증, 조회, 판정(`judge` 모듈), 평소 기능, 관리 기능을 얹는다. 판정은 요청 하나당 MySQL 트랜잭션 하나이고, 좌석은 조건부 갱신으로, 상한과 시간 겹침은 DB 제약으로 판정한다. 화면은 `frontend/nextjs`의 Next.js 앱이며 브라우저가 예약 API를 직접 호출한다. 문지기(Redis), 동시 처리 상한, 조회 캐시, 연결 풀 분리는 넣지 않는다(Part E, F).

**Tech Stack:** Rust 1.100, Axum 0.8, sqlx 0.8(MySQL), `jsonwebtoken`, `argon2`, `uuid`(v7), `tower-http`(CORS), Next.js(App Router, TypeScript), Vitest, Docker Compose.

**Spec:** [PLAN.md](../../../PLAN.md)(개정 2) 3장(규칙·응답 종류), 6.1(예약 흐름의 4번 "확정"), 6.4(스키마), 6.5(인증·화면). [phase1-PLAN.md](../PLAN.md) 4장(기능), 9장의 "B 기능과 L1". 작업 지침은 [CLAUDE.md](../../../CLAUDE.md).

## Global Constraints

- 전부 Docker 안에서 실행한다. 프런트엔드도 Node 컨테이너에서 개발·빌드·테스트한다. 호스트에 node를 설치하지 않는다.
- 소스 위치: 공용은 `backend/common/rust/`, 예약 API는 `backend/phase1/rust-axum/`, 화면은 `frontend/nextjs/`.
- DB 스키마는 추가만 한다. 이미 적용된 `0001_init.sql`은 고치지 않고 `0002_*.sql`을 추가한다.
- 판정은 원자적이다: 멱등 키 확인, 오픈 여부, 좌석, 중복, 상한, 시간 겹침, 기록이 **하나의 트랜잭션**이다. 실패하면 트랜잭션 전체를 되돌린다(부분 반영 없음).
- 트랜잭션 안에서 외부 호출을 하지 않는다.
- 오픈·마감 여부는 트랜잭션 안의 `NOW(6)`로 판정한다. API 서버의 시계나 클라이언트가 보낸 시각을 쓰지 않는다.
- 잠금 순서를 모든 트랜잭션에서 지킨다: `classes` → `reservations` → `user_round_quota` → `user_slots` → `reservation_events`.
- 응답 종류와 HTTP 상태 코드는 아래 표를 따른다. 본문은 항상 `{"code": "<코드>", "message": "<한국어 설명>", ...}`.
- 예약 경로에서 사용자 확인을 위해 DB를 조회하지 않는다(토큰 서명 검증만).
- 모든 조회·예약은 토큰의 단지(`complex_id`) 안으로 제한한다. 다른 단지의 자원은 403이다.
- DB 최종 방어선(유일 제약, CHECK)을 제거하거나 우회하지 않는다.
- Rust: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` 통과. 요청 처리 경로에서 `unwrap`/`expect` 금지. 고정 쿼리는 sqlx 매크로로 쓰고 `make sqlx-prepare`로 `.sqlx/`를 갱신해 커밋한다.
- 비밀번호 검증(argon2)은 `spawn_blocking`으로 실행한다.
- 주석·문서·화면 문구는 한국어, 식별자는 영어.
- 크레이트·패키지 버전은 작성 시점의 안정판을 쓰고 잠금 파일을 커밋한다.

### 응답 종류와 HTTP 상태

| 코드 | HTTP | 뜻 |
|---|---|---|
| `CONFIRMED` | 201 | 예약 확정 (같은 멱등 키의 재요청이면 200) |
| `CANCELLED` | 200 | 취소 완료 (이미 취소된 예약의 재요청 포함) |
| `SOLD_OUT`, `DUPLICATE`, `LIMIT_EXCEEDED`, `TIME_CONFLICT`, `NOT_OPEN`, `CLOSED` | 409 | 업무상 거절 |
| `BUSY` | 503 + `Retry-After: 1` | 교착·잠금 대기로 처리하지 못함. 아무것도 바뀌지 않았다 |
| `UNKNOWN` | 503 | 커밋 결과를 확인하지 못함. 같은 멱등 키로 재시도하거나 내 예약을 조회한다 |
| `IDEMPOTENCY_KEY_REUSED` | 422 | 같은 멱등 키로 다른 반·다른 작업을 요청 |
| `BAD_REQUEST` | 400 | 멱등 키 없음·형식 오류, 본문 오류 |
| `UNAUTHORIZED` | 401 | 토큰 없음·만료·위조, 로그인 실패 |
| `FORBIDDEN` | 403 | 다른 단지의 자원, 남의 예약, 관리자 아님 |
| `NOT_FOUND` | 404 | 없는 회차·반·예약 |

판정이 여러 거절 사유에 해당하면 다음 순서로 먼저 걸리는 것을 응답한다: `NOT_OPEN`/`CLOSED` → `SOLD_OUT` → `DUPLICATE` → `LIMIT_EXCEEDED` → `TIME_CONFLICT`.

## Review Focus

1. **같은 멱등 키로 다른 반을 요청** — `IDEMPOTENCY_KEY_REUSED`(422)이고 DB는 아무것도 바뀌지 않는다. (Task 3)
2. **단지 경계와 소유권** — 다른 단지의 회차·반 조회와 예약은 403, 남의 예약 취소는 403, 토큰의 단지를 바꿔 치기한 위조 토큰은 401. (Task 6)
3. **교착과 잠금 대기** — 재시도 후에도 실패하면 `BUSY`이고 `UNKNOWN`이 아니다. 어떤 경우에도 부분 반영이 없다(검증 도구로 확인). (Task 5)
4. **취소의 경계** — 이미 취소된 예약을 다시 취소해도 200이고 좌석이 두 번 반환되지 않는다. 취소 직후 같은 반을 다시 예약할 수 있다. 마감 후 취소는 `CLOSED`. (Task 4)
5. **잘못된 입력** — 멱등 키가 없거나 빈 값이거나 64자를 넘음, 숫자가 아닌 경로, 없는 반 ID, 깨진 JSON 본문은 400/404이고 500이 아니다. (Task 6)
6. **화면의 연타** — 예약 버튼을 빠르게 두 번 눌러도 요청은 같은 멱등 키를 쓰고, 응답이 올 때까지 버튼이 비활성이다. (Task 9)

## File Structure

```
backend/common/rust/
├── migrations/0002_part_b.sql                 # is_admin, notices, visits, 범위 CHECK
└── crates/
    ├── domain/src/outcome.rs                  # 응답 종류
    └── seeder/src/{config.rs, generate.rs, insert.rs}   # 관리자, 공지 생성
backend/phase1/rust-axum/crates/api/
├── src/
│   ├── auth.rs                                # 토큰 발급·검증, AuthUser 추출기, 로그인
│   ├── error.rs                               # ApiError → HTTP 응답
│   ├── judge/{mod.rs, reserve.rs, cancel.rs, db_error.rs}   # 판정 트랜잭션
│   ├── handlers/{reservations.rs, catalog.rs, background.rs, admin.rs}
│   ├── routes.rs, config.rs, metrics.rs, lib.rs, main.rs    # (수정)
└── tests/
    ├── common/mod.rs                          # 테스트 데이터, 요청 도우미
    ├── auth.rs, judge_reserve.rs, judge_cancel.rs, judge_concurrency.rs
    └── http_reservations.rs, http_catalog.rs, http_background_admin.rs
frontend/nextjs/                               # Next.js 앱
├── src/lib/{api.ts, schedule.ts, session.ts}  # API 호출, 일정 표시, 로그인 상태
├── src/lib/*.test.ts
└── src/app/{login,me,admin}/page.tsx, src/app/page.tsx
infra/docker-compose.yml                       # web 서비스 추가
scenarios/phase1_dev.toml                       # 이미 열려 있는 회차(화면 확인용)
scripts/e2e-reserve.sh                         # 로그인 → 예약 → 취소 → 검증
```

---

### Task 1: 스키마 추가와 가상 데이터 확장

**Files:**
- Create: `backend/common/rust/migrations/0002_part_b.sql`, `scenarios/phase1_dev.toml`
- Modify: `backend/common/rust/crates/seeder/src/{config.rs, generate.rs, insert.rs}`, `backend/common/rust/crates/seeder/tests/seed.rs`, `backend/common/rust/crates/verifier/tests/schema.rs`, `scenarios/phase1_base.toml`

**Interfaces:**
- Produces:
  - `users.is_admin TINYINT(1) NOT NULL DEFAULT 0`
  - `notices (id, complex_id, title VARCHAR(200), body TEXT, created_at)`, `INDEX(complex_id, id)`
  - `visits (id, complex_id, user_id, created_at)`, `INDEX(complex_id)`
  - CHECK 추가: `classes`의 `start_block + block_count <= 144`와 `days_mask BETWEEN 1 AND 127`, `rounds`의 `close_at > open_at`와 `max_per_user > 0`
  - `SeedConfig`에 `notices_per_complex: u64`(serde 기본값 20). 단지마다 첫 번째 사용자(`c{id}_u1`)가 관리자다.
  - `SeedSummary`에 `notices: u64`
  - `scenarios/phase1_dev.toml`: `phase1_base.toml`과 같되 `open_at = "2026-01-01T00:00:00Z"`, `close_at = "2099-12-31T00:00:00Z"`(항상 열려 있음), `users_per_complex = 200`

- [ ] **Step 1: 실패하는 테스트 작성**
  - `schema.rs`에 추가: `class_past_midnight_is_rejected`(`start_block=143, block_count=2` → 3819), `round_closing_before_open_is_rejected`(→ 3819), `every_table_has_complex_id`는 그대로 통과해야 한다(새 테이블에도 `complex_id`).
  - `seed.rs`에 추가: `first_user_of_each_complex_is_admin`(`c1_u1`, `c2_u1`만 `is_admin = 1`, 합계 2), `notices_are_seeded`(단지 2 × 공지 3 = 6행, `SeedSummary.notices == 6`).
- [ ] **Step 2: 실패 확인.** Run: `cargo test -p verifier --test schema && cargo test -p seeder` — Expected: 새 테스트 4개 FAIL.
- [ ] **Step 3: 마이그레이션과 seeder 구현.** `--reset`의 테이블 목록에 `notices`, `visits` 추가.
- [ ] **Step 4: 통과 확인.** Run: 같은 명령 — Expected: schema 10 passed, seeder 8 passed. 이어서 `make migrate` → `Applied 2/migrate part b`, `make seed SEED_ARGS=--reset SCENARIO=scenarios/phase1_dev.toml` → `"users":200`.
- [ ] **Step 5: Commit** — `feat: Part B 스키마 추가와 가상 데이터 확장`

### Task 2: 인증 (로그인, 토큰, 추출기)

**Files:**
- Create: `api/src/auth.rs`, `api/src/error.rs`, `api/tests/common/mod.rs`, `api/tests/auth.rs`
- Modify: `api/src/{config.rs, lib.rs, routes.rs}`, `api/Cargo.toml`, `infra/docker-compose.yml`

**Interfaces:**
- Produces:
  - `AppConfig`에 `jwt_secret: String`(`JWT_SECRET`, 필수, 32바이트 미만이면 거절), `token_ttl_sec: u64`(`TOKEN_TTL_SEC`, 기본 43200). compose의 `api` 서비스에 개발용 `JWT_SECRET` 값을 둔다.
  - `AppState`에 `auth: Arc<auth::TokenKeys>`. `AppState::new(pool, &AppConfig) -> Result<Self, …>`로 바뀐다(Part A 테스트의 호출부 수정).
  - `pub struct AuthUser { pub user_id: u64, pub complex_id: u64, pub is_admin: bool }` — `FromRequestParts` 구현. `Authorization: Bearer <token>`을 서명·만료만 검증한다(DB 조회 없음). 실패하면 `ApiError::Unauthorized`.
  - `pub enum ApiError { BadRequest(String), Unauthorized, Forbidden, NotFound, IdempotencyKeyReused, Busy, Unknown, Rejected(domain::Outcome), Internal }` — `IntoResponse`. 위 표의 상태 코드와 본문으로 바뀐다. `Internal`은 500 `{"code":"INTERNAL"}`이며 원인은 로그에만 남긴다.
  - `POST /api/v1/auth/login` 본문 `{"login","password"}` → 200 `{"token","user_id","complex_id","name","is_admin"}`. 없는 계정과 틀린 비밀번호는 같은 401 응답이다.
  - 토큰: HS256, 클레임 `sub`(user_id), `cid`(complex_id), `adm`(bool), `exp`.
  - `tests/common/mod.rs`: `pub async fn seed_small(pool) -> Fixture`(단지 2, 단지당 사용자 30, 반 6 — 정원 2짜리 반 A, A와 시간이 겹치는 반 B, 겹치지 않는 반 C·D·E, 정원 1짜리 반 F — 회차는 열려 있음), `pub fn app(pool) -> Router`, `pub async fn login(app, login) -> String`(토큰), `pub async fn call(app, method, path, token, idem_key, body) -> (StatusCode, serde_json::Value)`, `pub fn token_for(user_id, complex_id) -> String`(로그인 없이 발급 — 동시 실행 테스트용).

- [ ] **Step 1: 실패하는 테스트 작성** (`tests/auth.rs`):
  - `login_returns_token_and_identity`: `c1_u2` / `test-password` → 200, `complex_id == 1`, `is_admin == false`.
  - `first_user_is_admin`: `c1_u1` → `is_admin == true`.
  - `wrong_password_and_unknown_user_get_the_same_401`: 두 응답의 상태와 본문이 같다.
  - `protected_route_requires_token`: 토큰 없이 `GET /api/v1/me/reservations` → 401.
  - `tampered_token_is_rejected`: 토큰의 페이로드에서 `cid`를 바꾼 것 → 401.
  - `expired_token_is_rejected`: `exp`가 과거인 토큰 → 401.
  - `config.rs` 단위 테스트: `JWT_SECRET` 없음과 31바이트는 `Err`.
- [ ] **Step 2: 실패 확인.** Run: `cargo test -p api --test auth` — Expected: 컴파일 실패.
- [ ] **Step 3: 구현.** `GET /api/v1/me/reservations`는 이 Task에서 빈 목록을 돌려주는 자리만 만든다(Task 6에서 채운다).
- [ ] **Step 4: 통과 확인.** Expected: auth 6 passed, 기존 http 6 passed.
- [ ] **Step 5: Commit** — `feat(api): 로그인과 토큰 인증`

### Task 3: 예약 판정

**Files:**
- Create: `domain/src/outcome.rs`, `api/src/judge/{mod.rs, reserve.rs, db_error.rs}`, `api/tests/judge_reserve.rs`
- Modify: `domain/src/lib.rs`, `api/src/lib.rs`, `api/Cargo.toml`(`uuid` v7, `domain` 경로 의존성)

**Interfaces:**
- Produces:
  - `domain::Outcome { Confirmed, Cancelled, SoldOut, Duplicate, LimitExceeded, TimeConflict, NotOpen, Closed }` — `as_str()`이 `"CONFIRMED"` 등을 돌려준다. serde는 같은 문자열.
  - `pub struct ReserveInput { pub complex_id: u64, pub user_id: u64, pub round_id: u64, pub class_id: u64, pub idem_key: String }`
  - `pub enum ReserveResult { Confirmed { reservation_id: u64, replayed: bool }, Rejected(Outcome) }`
  - `pub enum JudgeError { NotFound, Forbidden, IdempotencyKeyReused, Busy, Unknown, Db(sqlx::Error) }`
  - `pub async fn judge::reserve(pool: &MySqlPool, input: &ReserveInput) -> Result<ReserveResult, JudgeError>`
  - `db_error.rs`: `pub fn classify(err: &sqlx::Error) -> DbFailure` — `Duplicate { index: String }`(1062), `CheckViolated { name: String }`(3819), `Deadlock`(1213), `LockWaitTimeout`(1205), `ConnectionLost`, `Other`. 유일 인덱스와 CHECK의 이름은 오류 메시지에서 읽는다(예: `uq_reservations_class_user`, `ck_quota_within_max`).

**트랜잭션의 순서** (이 순서 자체가 결정 사항이다):

1. 멱등 확인: `reservation_events`에서 `(complex_id, user_id, idem_key)`를 찾는다. 있으면 — 같은 `class_id`이고 `kind = 'CONFIRMED'`면 `Confirmed { replayed: true }`, 아니면 `IdempotencyKeyReused`.
2. 반과 회차를 읽는다(잠금 없음): 반이 없으면 `NotFound`, 반의 `complex_id`가 입력과 다르거나 반의 `round_id`가 입력과 다르면 `Forbidden`/`NotFound`. `NOW(6) < open_at`이면 `NotOpen`, `NOW(6) >= close_at`이면 `Closed`.
3. 좌석: `UPDATE classes SET reserved = reserved + 1 WHERE id = ? AND reserved < capacity`. 영향 행이 0이면 `SoldOut`.
4. 예약 행: `SELECT id, status FROM reservations WHERE class_id = ? AND user_id = ? FOR UPDATE`. `CONFIRMED`면 `Duplicate`. 다른 상태면 그 행을 `CONFIRMED`로 갱신. 없으면 INSERT.
5. 상한: `INSERT INTO user_round_quota (…, reserved_count, max_count) VALUES (…, 1, ?) ON DUPLICATE KEY UPDATE reserved_count = reserved_count + 1`. `ck_quota_within_max` 위반이면 `LimitExceeded`.
6. 시간 칸: `INSERT INTO user_slots (…) SELECT … FROM class_slots WHERE class_id = ?`. 기본 키 중복이면 `TimeConflict`.
7. 이벤트: `reservation_events`에 INSERT(`event_id`는 UUID v7, `kind = 'CONFIRMED'`, `idem_key`), `reservations.last_event_id` 갱신. `uq_events_idem` 중복(같은 키의 동시 요청)이면 트랜잭션을 되돌리고 1번부터 한 번 다시 한다.
8. 커밋.

- 거절이면 트랜잭션을 되돌리고 `Rejected(outcome)`을 돌려준다.
- 교착(1213)이나 잠금 대기 시간 초과(1205)면 되돌리고 처음부터 다시 한다. 최대 2회 재시도(설정값 `JUDGE_MAX_RETRIES`, 기본 2) 후에도 실패하면 `Busy`.
- 커밋 호출이 오류를 내거나 연결이 끊기면 `Unknown`. 커밋 이전 단계의 연결 오류는 `Busy`(커밋 전이므로 반영되지 않았다).

- [ ] **Step 1: 실패하는 테스트 작성** (`tests/judge_reserve.rs`, 각각 `#[sqlx::test]`, `seed_small` 사용, 판정 뒤 DB 상태도 확인):
  - `confirms_and_records_everything`: 결과 `Confirmed { replayed: false }`. `classes.reserved == 1`, 예약 행 `CONFIRMED`, 상한 행 `reserved_count == 1`, `user_slots` 행 수 == 반의 시간 칸 수, 이벤트 1건이고 `last_event_id`가 그 이벤트.
  - `sold_out_when_full`: 정원 1짜리 반 F를 두 사용자가 차례로 → 둘째는 `Rejected(SoldOut)`, `reserved == 1`.
  - `duplicate_when_already_confirmed`: 같은 사용자가 다른 멱등 키로 같은 반 → `Rejected(Duplicate)`, `reserved == 1`.
  - `limit_exceeded_on_fourth_class`: C, D, E 확정 뒤 A → `Rejected(LimitExceeded)`, A의 `reserved == 0`.
  - `time_conflict_on_overlapping_class`: A 확정 뒤 B → `Rejected(TimeConflict)`, B의 `reserved == 0`, 상한 행 `reserved_count == 1`.
  - `not_open_before_open_time`와 `closed_after_close_time`: 회차 시각을 바꾼 뒤 → `NotOpen` / `Closed`.
  - `same_key_replays_the_confirmation`: 같은 키로 두 번 → 둘째는 `Confirmed { replayed: true }`와 같은 `reservation_id`, `reserved == 1`, 이벤트 1건.
  - `same_key_for_another_class_is_rejected`: 같은 키로 반 C → `Err(IdempotencyKeyReused)`, C의 `reserved == 0`.
  - `unknown_class_is_not_found`와 `class_of_another_complex_is_forbidden`.
  - `rejection_leaves_no_trace`: 위 거절 사례들 뒤에 `verifier::run_checks`가 위반 0건.
  - `db_error.rs` 단위 테스트: 실제 DB에서 1062와 3819를 일으켜 인덱스·제약 이름이 맞게 읽히는지.
- [ ] **Step 2: 실패 확인.** Run: `cargo test -p api --test judge_reserve` — Expected: 컴파일 실패.
- [ ] **Step 3: 구현.** `api`의 개발 의존성에 `verifier`(경로)를 추가한다.
- [ ] **Step 4: 통과 확인.** Expected: judge_reserve 12 passed, `db_error` 단위 테스트 통과. `make sqlx-prepare`.
- [ ] **Step 5: Commit** — `feat(api): 예약 판정 트랜잭션`

### Task 4: 취소 판정

**Files:**
- Create: `api/src/judge/cancel.rs`, `api/tests/judge_cancel.rs`
- Modify: `api/src/judge/mod.rs`

**Interfaces:**
- Consumes: Task 3의 `JudgeError`, `db_error::classify`.
- Produces:
  - `pub struct CancelInput { pub complex_id: u64, pub user_id: u64, pub reservation_id: u64, pub idem_key: String }`
  - `pub enum CancelResult { Cancelled { replayed: bool }, Rejected(Outcome) }` — 거절은 `Closed`뿐이다.
  - `pub async fn judge::cancel(pool: &MySqlPool, input: &CancelInput) -> Result<CancelResult, JudgeError>`

**트랜잭션의 순서**: 예약 행을 잠금 없이 읽어 `class_id`를 안다(없으면 `NotFound`, `user_id`가 다르면 `Forbidden`) → 이미 `CONFIRMED`가 아니면 `Cancelled { replayed: true }` → 마감 확인(`Closed`) → `UPDATE classes SET reserved = reserved - 1 WHERE id = ? AND reserved > 0` → 예약 행을 `FOR UPDATE`로 다시 읽어 여전히 `CONFIRMED`인지 확인(아니면 되돌리고 `replayed: true`) → 상태를 `CANCELLED`로 → 상한 행 `reserved_count - 1` → 이 반의 `user_slots` 삭제(`class_id` 조건) → `CANCELLED` 이벤트 기록과 `last_event_id` 갱신 → 커밋. 교착·시간 초과·커밋 실패의 처리는 Task 3과 같다.

- [ ] **Step 1: 실패하는 테스트 작성** (`tests/judge_cancel.rs`):
  - `cancel_returns_the_seat_and_clears_everything`: 확정 뒤 취소 → `reserved == 0`, 상태 `CANCELLED`, 상한 `reserved_count == 0`, `user_slots` 0행, 이벤트 2건(마지막이 `CANCELLED`).
  - `cancelling_twice_is_idempotent`: 두 번째도 `Cancelled { replayed: true }`, `reserved`가 음수가 되거나 두 번 줄지 않는다.
  - `can_reserve_again_after_cancel`: 취소 뒤 같은 반 재예약 → `Confirmed`, 예약 행은 여전히 1행이고 `reservation_id`가 같다.
  - `seat_freed_by_cancel_goes_to_another_user`: 정원 1짜리 반 F에서 U1 확정 → U2 `SoldOut` → U1 취소 → U2 확정.
  - `cancel_frees_the_time_slots`: A 확정, 취소 뒤 겹치는 반 B → `Confirmed`.
  - `cannot_cancel_someone_elses_reservation`: `Err(Forbidden)`, 상태 변화 없음.
  - `cancel_after_close_is_rejected`: `Rejected(Closed)`.
  - `unknown_reservation_is_not_found`.
  - 각 테스트 끝에 `verifier::run_checks` 위반 0건.
- [ ] **Step 2: 실패 확인.** Expected: 컴파일 실패.
- [ ] **Step 3: 구현.**
- [ ] **Step 4: 통과 확인.** Expected: 8 passed. `make sqlx-prepare`.
- [ ] **Step 5: Commit** — `feat(api): 취소 판정 트랜잭션`

### Task 5: 동시 실행 테스트

**Files:**
- Create: `api/tests/judge_concurrency.rs`
- Modify: `api/tests/common/mod.rs`, 필요하면 `api/src/judge/*`

**Interfaces:**
- Consumes: `judge::reserve`, `judge::cancel`, `verifier::run_checks`.
- Produces: `common::wide_pool(pool: &MySqlPool, max: u32) -> MySqlPool` — 테스트 DB에 붙는 연결 수가 넉넉한 풀(`pool.connect_options()`로 새로 만든다. `#[sqlx::test]`의 기본 풀은 연결 수가 적다).

모든 테스트는 `tokio::spawn`으로 요청을 동시에 보내고 `multi_thread` 런타임에서 돈다. 각 테스트 끝에 `verifier::run_checks`가 위반 0건이어야 한다.

- [ ] **Step 1: 테스트 작성**:
  - `last_seat_goes_to_exactly_one_of_many`: 정원 1짜리 반 F에 서로 다른 사용자 25명이 동시에 → `Confirmed` 정확히 1, 나머지는 `SoldOut` 또는 `Err(Busy)`, `reserved == 1`.
  - `same_user_concurrent_requests_confirm_once`: 한 사용자가 같은 반에 서로 다른 키 10개로 동시에 → `Confirmed` 정확히 1, 나머지 `Duplicate`(또는 `Busy`).
  - `same_key_concurrent_requests_share_one_reservation`: 같은 키 10개 동시에 → `Confirmed`인 응답은 모두 같은 `reservation_id`, 이벤트 1건, `reserved == 1`.
  - `limit_holds_under_concurrency`: 한 사용자가 겹치지 않는 반 C·D·E와 정원 2짜리 A에 동시에(상한 3) → `Confirmed` 정확히 3.
  - `time_conflict_holds_under_concurrency`: 한 사용자가 겹치는 A와 B에 동시에 → `Confirmed` 정확히 1.
  - `cancel_racing_with_reserve_never_loses_or_duplicates_a_seat`: 정원 1짜리 F에서 U1이 취소하는 동안 U2~U10이 예약 → 끝난 뒤 `reserved`는 0 또는 1이고 확정 행 수와 같다.
  - `random_storm_keeps_invariants`: 사용자 30명이 반 6개에 예약·취소 600건을 무작위로(초깃값 고정) 동시 20개씩 → `Err(Unknown)`과 `Err(Db(_))`가 한 건도 없다. 검증 도구 위반 0건. `Busy` 건수를 출력한다.
- [ ] **Step 2: 실행.** Run: `cargo test -p api --test judge_concurrency -- --test-threads=1` — Task 3·4의 구현이 맞다면 통과한다. **실패하면 그것이 이 Task의 발견이다**: superpowers:systematic-debugging으로 원인을 찾고 `judge`를 고친다(증상에 맞춰 테스트를 바꾸지 않는다).
- [ ] **Step 3: 반복 실행으로 흔들림 확인.** Run: 같은 명령을 20회 반복(셸 반복문) — Expected: 20회 모두 통과.
- [ ] **Step 4: 방어선 확인(변이 검사).** `reserve.rs`의 좌석 조건 `AND reserved < capacity`를 잠시 지우고 `last_seat_goes_to_exactly_one_of_many`를 돌린다 — Expected: DB의 CHECK 위반이 `Internal`/오류로 드러나거나 테스트가 실패한다(조용히 통과하면 테스트가 약한 것이다). 확인 후 원복.
- [ ] **Step 5: Commit** — `test(api): 판정의 동시 실행 테스트`

### Task 6: 예약·조회 HTTP 엔드포인트

**Files:**
- Create: `api/src/handlers/{mod.rs, reservations.rs, catalog.rs}`, `api/tests/{http_reservations.rs, http_catalog.rs}`
- Modify: `api/src/{routes.rs, metrics.rs, config.rs}`, `api/Cargo.toml`(`tower-http` cors)

**Interfaces:**
- Consumes: `AuthUser`, `ApiError`, `judge::{reserve, cancel}`.
- Produces (모두 토큰 필요):
  - `GET /api/v1/rounds/current` → `{"round_id","target_month","open_at_ms","close_at_ms","max_per_user","server_time_ms"}` — 토큰의 단지의 가장 최근 회차. 없으면 404.
  - `GET /api/v1/rounds/{round_id}/classes` → `{"classes":[{"class_id","course_name","instructor_name","days_mask","start_block","block_count","capacity"}]}` (반 ID 순)
  - `GET /api/v1/rounds/{round_id}/availability` → `{"as_of_ms","classes":[{"class_id","remaining"}]}` — 회차 전체를 쿼리 한 번으로.
  - `POST /api/v1/rounds/{round_id}/classes/{class_id}/reservations` (헤더 `Idempotency-Key`) → 201/200 `{"code":"CONFIRMED","reservation_id","request_id"}`. `request_id`는 받은 멱등 키다.
  - `DELETE /api/v1/reservations/{reservation_id}` (헤더 `Idempotency-Key`) → 200 `{"code":"CANCELLED","request_id"}`
  - `GET /api/v1/me/reservations` → `{"reservations":[{"reservation_id","class_id","course_name","instructor_name","days_mask","start_block","block_count","status"}]}` — `CONFIRMED`만.
  - 멱등 키 규칙: 1~64자, ASCII 영숫자와 `-`, `_`만. 아니면 400.
  - 지표: 예약·취소 응답마다 `reservation_outcomes_total{outcome}` 증가(`CONFIRMED`, `SOLD_OUT`, …, `BUSY`, `UNKNOWN`). 트랜잭션 시작에서 `db_pool_acquire_duration_seconds{pool="default"}` 기록.
  - 일치하는 경로가 없는 요청의 `method` 라벨은 `other`로 묶는다(Part A에서 넘긴 항목).
  - CORS: `CORS_ALLOWED_ORIGIN`(기본 `http://localhost:3000`)에서 오는 요청과 `Authorization`, `Idempotency-Key`, `Content-Type`, `X-Traffic-Kind` 헤더를 허용.

- [ ] **Step 1: 실패하는 테스트 작성**:
  - `http_reservations.rs`: `reserve_returns_201_then_200_on_replay`, `rejections_are_409_with_code`(SOLD_OUT과 DUPLICATE), `missing_or_malformed_idempotency_key_is_400`(없음, 빈 값, 65자, 공백 포함), `key_reuse_for_another_class_is_422`, `class_of_another_complex_is_403`, `unknown_class_is_404`, `non_numeric_path_is_400_or_404_not_500`, `cancel_returns_200_and_is_idempotent`, `cannot_cancel_someone_elses_reservation_403`, `my_reservations_lists_only_confirmed`, `outcome_counter_increments`(`reservation_outcomes_total{outcome="CONFIRMED"} 1`과 `{outcome="SOLD_OUT"} 1`).
  - `http_catalog.rs`: `current_round_belongs_to_my_complex`, `classes_lists_my_complex_only`, `round_of_another_complex_is_403`, `availability_reflects_reservations`(예약 1건 뒤 `remaining == capacity - 1`), `cors_preflight_allows_configured_origin_only`.
- [ ] **Step 2: 실패 확인.** Expected: 컴파일 실패.
- [ ] **Step 3: 구현.**
- [ ] **Step 4: 통과 확인.** Expected: http_reservations 11 passed, http_catalog 5 passed. `make sqlx-prepare`.
- [ ] **Step 5: Commit** — `feat(api): 예약·취소·조회 엔드포인트`

### Task 7: 평소 기능과 관리 기능

**Files:**
- Create: `api/src/handlers/{background.rs, admin.rs}`, `api/tests/http_background_admin.rs`
- Modify: `api/src/routes.rs`

**Interfaces:**
- Produces:
  - `GET /api/v1/bg/notices` → `{"notices":[{"id","title","created_at_ms"}]}` — 토큰의 단지, 최신 20건.
  - `GET /api/v1/bg/me` → `{"user_id","login","name","dong","ho"}` — DB에서 읽는다(평소 기능은 DB를 쓰는 것이 목적이다).
  - `POST /api/v1/bg/visits` → 201 `{"id"}` — 방문 기록 한 행 추가.
  - `GET /api/v1/admin/rounds/{round_id}/status` → `{"round_id","open_at_ms","close_at_ms","classes":[{"class_id","course_name","capacity","reserved"}]}` — 관리자만, 자기 단지만.
  - `PUT /api/v1/admin/rounds/{round_id}/schedule` 본문 `{"open_at_ms","close_at_ms"}` → 200. `close_at_ms <= open_at_ms`면 400. 관리자만, 자기 단지만.
- 범위 결정: 강좌·반·회차를 만드는 관리 기능은 넣지 않는다. 가상 데이터 생성기가 그 역할을 한다. 관리 기능은 실험에 필요한 "현황 조회"와 "오픈 시각 변경"뿐이다.

- [ ] **Step 1: 실패하는 테스트 작성**: `notices_are_limited_to_my_complex`, `bg_me_returns_my_profile`, `visit_is_recorded`(행 수 +1), `status_requires_admin`(일반 사용자 403), `status_of_another_complex_is_403`, `schedule_change_takes_effect_on_judging`(오픈을 미래로 바꾸면 예약이 `NOT_OPEN` 409, 다시 과거로 바꾸면 201), `schedule_rejects_close_before_open`(400).
- [ ] **Step 2: 실패 확인.** Expected: 컴파일 실패.
- [ ] **Step 3: 구현.**
- [ ] **Step 4: 통과 확인.** Expected: 7 passed. `make sqlx-prepare`, `make lint && make test` 전체 통과.
- [ ] **Step 5: Commit** — `feat(api): 평소 기능과 관리 기능`

### Task 8: 프런트엔드 뼈대

**Files:**
- Create: `frontend/nextjs/`(create-next-app 생성물), `frontend/nextjs/src/lib/{api.ts, schedule.ts, session.ts}`, `frontend/nextjs/src/lib/{schedule.test.ts, api.test.ts}`, `frontend/nextjs/vitest.config.ts`
- Modify: `infra/docker-compose.yml`, `Makefile`, `.env.example`, `frontend/nextjs/README.md`

**Interfaces:**
- Produces:
  - compose 서비스 `web`: 이미지 `node:24-slim`(작성 시점의 LTS. 없으면 그 시점의 최신 LTS로 하고 기록), 작업 디렉터리 `/workspace/frontend/nextjs`, 저장소를 `/workspace`에 마운트, `node_modules`는 이름 있는 볼륨, 명령 `npm run dev`, 포트 `${WEB_HOST_PORT:-3000}:3000`, 환경 변수 `NEXT_PUBLIC_API_BASE_URL=http://localhost:${API_HOST_PORT:-8080}`.
  - Make 대상: `web`(기동), `web-stop`, `web-test`(`npm test`), `web-lint`(`npm run lint && npx tsc --noEmit`), `web-install`(`npm ci`).
  - 앱 생성: `web` 이미지 안에서 `npx create-next-app@latest`(TypeScript, App Router, `src/` 디렉터리, ESLint, Tailwind 없음, import alias `@/*`).
  - `schedule.ts`: `formatDays(daysMask: number): string`(예: `0b0001010` → `"화·목"`), `formatTime(startBlock: number, blockCount: number): string`(예: `(60, 6)` → `"10:00~11:00"`, `(65, 5)` → `"10:50~11:40"`), `formatCountdown(ms: number): string`(예: `65000` → `"1분 5초"`, 0 이하는 `"오픈"`).
  - `session.ts`: `saveSession`, `loadSession`, `clearSession` — `sessionStorage`에 토큰과 사용자 정보를 둔다(실험용. 운영에서는 스크립트가 읽을 수 없는 쿠키를 권고한다고 README에 적는다).
  - `api.ts`: `class ApiError extends Error { status: number; code: string }`, `newIdempotencyKey(): string`(`crypto.randomUUID()`), 그리고 엔드포인트별 함수 — `login`, `currentRound`, `classes`, `availability`, `reserve(roundId, classId, idemKey)`, `cancel(reservationId, idemKey)`, `myReservations`, `adminStatus`, `adminSetSchedule`. 모든 요청에 토큰과 `X-Traffic-Kind`(조회는 `browse`, 예약·취소는 `reserve`)를 붙인다. 2xx가 아니면 본문의 `code`로 `ApiError`를 던진다.
  - `messageFor(code: string): string` — 응답 코드를 화면 문구로 바꾼다(예: `SOLD_OUT` → `"마감되었습니다."`, `BUSY` → `"요청이 많습니다. 잠시 후 다시 시도해 주세요."`, `UNKNOWN` → `"결과를 확인하지 못했습니다. 내 예약에서 확인해 주세요."`).

- [ ] **Step 1: 앱 생성과 compose·Makefile 추가.** Run: `make web` 후 `curl -s -o /dev/null -w '%{http_code}' localhost:3000` — Expected: `200`.
- [ ] **Step 2: 실패하는 테스트 작성** (Vitest):
  - `schedule.test.ts`: 위 예시 값 전부, 그리고 `formatDays(0b0011111)` → `"월~금"`, `formatDays(0b0010101)` → `"월·수·금"`, `formatTime(0, 6)` → `"00:00~01:00"`.
  - `api.test.ts`(`fetch`를 가짜로 바꿔서): 요청에 `Authorization`과 `Idempotency-Key`가 들어간다, 409 응답은 `ApiError`의 `code`가 본문의 `code`와 같다, 본문이 JSON이 아닌 5xx는 `code === "NETWORK"`, `messageFor`가 표의 모든 코드에 대해 빈 문자열이 아니다.
- [ ] **Step 3: 실패 확인.** Run: `make web-test` — Expected: FAIL (모듈 없음).
- [ ] **Step 4: 구현.**
- [ ] **Step 5: 통과 확인.** Run: `make web-test && make web-lint` — Expected: 모두 통과.
- [ ] **Step 6: Commit** — `feat(web): 프런트엔드 뼈대와 API 호출 계층`

### Task 9: 화면

**Files:**
- Create: `frontend/nextjs/src/app/login/page.tsx`, `frontend/nextjs/src/app/me/page.tsx`, `frontend/nextjs/src/app/admin/page.tsx`, `frontend/nextjs/src/components/{ClassTable.tsx, ReserveButton.tsx, Countdown.tsx, Nav.tsx}`, `frontend/nextjs/src/components/ReserveButton.test.tsx`
- Modify: `frontend/nextjs/src/app/{page.tsx, layout.tsx, globals.css}`

**Interfaces:**
- Consumes: Task 8의 `api.ts`, `schedule.ts`, `session.ts`.
- Produces:
  - `/login`: 아이디·비밀번호 → 성공하면 `/`.
  - `/`(강좌 목록): 오픈까지 남은 시간(서버 시각 기준 — `currentRound`의 `server_time_ms`로 보정), 반 목록 표(강좌, 강사, 요일, 시간, 잔여석, 예약 버튼), 잔여석은 5초마다 `availability`로 갱신하고 "기준 시각"을 표시. 로그인하지 않았으면 `/login`으로.
  - `ReserveButton`: 누르면 멱등 키를 하나 만들어 요청한다. 응답이 올 때까지 비활성이다. `UNKNOWN`이나 네트워크 오류면 **같은 키로** 한 번 자동 재시도하고, 그래도 실패하면 문구를 보여 준다. 결과 문구는 `messageFor`.
  - `/me`: 내 예약 목록과 취소 버튼.
  - `/admin`: 관리자만. 반별 정원·확정 수 표, 오픈·마감 시각 변경("지금 오픈" 버튼 포함).
  - 화면은 기능 확인이 목적이다. 꾸밈은 최소로 하고 `globals.css`에 표와 버튼의 기본 모양만 둔다.

- [ ] **Step 1: 실패하는 테스트 작성** (`ReserveButton.test.tsx`, Testing Library):
  - `disables_while_waiting_and_sends_one_request_on_double_click`: 빠르게 두 번 눌러도 `reserve` 호출은 1회.
  - `retries_once_with_the_same_key_on_unknown`: 첫 응답이 `UNKNOWN`이면 두 번째 호출의 멱등 키가 첫 번째와 같다.
  - `shows_message_for_rejection`: `SOLD_OUT` → "마감되었습니다."
- [ ] **Step 2: 실패 확인.** Run: `make web-test` — Expected: FAIL.
- [ ] **Step 3: 구현.**
- [ ] **Step 4: 통과 확인.** Run: `make web-test && make web-lint` — Expected: 통과.
- [ ] **Step 5: 브라우저 확인.** `make seed SEED_ARGS=--reset SCENARIO=scenarios/phase1_dev.toml`, `make api`, `make web` 뒤 브라우저에서: `c1_u2`로 로그인 → 목록에 반 50개와 잔여석 → 한 반 예약 → "예약되었습니다" → `/me`에 표시 → 취소 → 목록의 잔여석 복구. `c1_u1`로 `/admin` 접속 → 확정 수 표시, 오픈 시각을 미래로 바꾸면 목록에 카운트다운이 보이고 예약이 "아직 오픈 전"으로 거절된다. 각 화면의 화면 캡처를 `notes/reports/phase1/part-b-screens/`에 남긴다.
- [ ] **Step 6: Commit** — `feat(web): 로그인, 강좌 목록·예약, 내 예약, 관리자 화면`

### Task 10: 전체 흐름 확인과 마무리

**Files:**
- Create: `scripts/e2e-reserve.sh`
- Modify: `Makefile`, `CLAUDE.md`, `docs/plans/phase1-PLAN.md`(12장의 처리된 항목 표시)

**Interfaces:**
- Produces:
  - `scripts/e2e-reserve.sh` — dev 컨테이너에서 `curl`과 `jq`로 실행: `c1_u2` 로그인 → `rounds/current` → `classes` → 첫 반 예약(201) → 같은 키로 재요청(200, 같은 `reservation_id`) → 다른 키로 같은 반(409 `DUPLICATE`) → `me/reservations`에 1건 → 취소(200) → 다시 취소(200) → `me/reservations`가 비어 있음. 단계마다 기대와 다르면 메시지와 함께 종료 코드 1.
  - Make 대상 `e2e` = `seed --reset`(dev 시나리오) → `api` → `e2e-reserve.sh` → `verify`(위반 0건) → `api-stop`.

- [ ] **Step 1: 스크립트와 대상 작성.**
- [ ] **Step 2: 실행.** Run: `make e2e` — Expected: 종료 코드 0, 마지막 줄 `e2e 통과`, verify `"violations":[]`.
- [ ] **Step 3: 실패 전파 확인.** 스크립트의 기대값 하나를 일부러 틀리게 바꿔 실행 — Expected: 종료 코드 1. 원복.
- [ ] **Step 4: 기존 것이 깨지지 않았는지.** Run: `make reset && make smoke` — Expected: 통과(Part A의 부하 골격은 로그인 없이 `/healthz`와 `/api/v1/time`만 호출하므로 그대로 동작한다).
- [ ] **Step 5: 문서 갱신.** CLAUDE.md의 "현재 상태"를 `phase 1 Part B 완료, Part C 시작 전`으로, "명령" 표에 `web`, `web-test`, `web-lint`, `e2e`를 추가. phase1-PLAN 12장에서 이번에 처리한 두 항목(스키마 CHECK, 지표의 메서드 라벨)을 지운다.
- [ ] **Step 6: 전체 확인.** Run: `make lint && make test && make web-lint && make web-test` — Expected: 모두 통과.
- [ ] **Step 7: Commit** — `feat: 예약 전체 흐름 확인 스크립트와 Part B 마무리`

---

## Part B 완료 기준

- 화면에서 로그인, 예약, 취소가 된다(브라우저 확인과 화면 캡처).
- `make e2e`가 통과하고 그 뒤 정합성 검증의 위반이 0건이다.
- 동시 실행 테스트 7개가 20회 반복 실행에서 모두 통과한다.
- `make lint && make test && make web-lint && make web-test`가 통과한다.

## 이 계획에 없는 것

- 부하 시나리오에 실제 로그인·예약 요청을 채우는 일, 성공 응답 기록, 1,500명 측정 (Part C)
- 현재 시스템을 닮은 기준선 L0 (Part D)
- 조회 캐시, 연결 풀 분리, 동시 처리 상한과 `BUSY`의 본격적인 사용 (Part E) — 이번 Part의 `BUSY`는 교착·잠금 대기에 대한 응답뿐이다
- Redis 입장 토큰 (Part F)
- 브라우저 자동화 테스트(Playwright), 강좌·반·회차 등록 화면, 화면 디자인
