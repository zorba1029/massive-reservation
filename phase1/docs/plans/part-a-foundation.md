# Step 1 Part A — 기반 Implementation Plan

> 이 문서는 완료된 작업의 기록이다. 경로는 작성 당시의 것이며(`backend/phase1/…`, `frontend/nextjs/…`, `infra/…`), 지금의 구조는 [CLAUDE.md](../../../CLAUDE.md)의 "저장소 구조"를 따른다.

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 명령 하나(`make smoke`)로 로컬 환경을 띄우고, 가상 데이터를 넣고, 빈 부하 테스트와 정합성 검증을 돌려 보고서를 얻는 기반을 만든다.

**Architecture:** Cargo 워크스페이스 두 개로 구성한다. 공용(`backend/common/rust/`: `domain`, `seeder`, `verifier`, DB 스키마)과 phase 1의 예약 API(`backend/phase1/rust-axum/`: `api`)다. 여기에 Docker Compose(MySQL, Prometheus, Grafana)를 더한다. 예약 기능은 아직 없다. API 서버는 상태 확인·서버 시각·지표 엔드포인트만 가지며, Part B가 그 위에 예약 로직을 얹는다. 스키마, 가상 데이터, 부하 시나리오, 검증 도구는 모든 phase가 공용으로 쓴다.

**Tech Stack:** Rust 1.100 (edition 2024), Axum, Tokio, sqlx(MySQL), clap, serde, `metrics` + `metrics-exporter-prometheus`, MySQL 8.4, k6, Prometheus, Grafana, Docker Compose v5, GNU Make. **모든 도구는 Docker 컨테이너 안에서 실행한다.**

**Spec:** [PLAN.md](../../../PLAN.md)(개정 2) — 3장(도메인·규칙), 4장(부하 모델), 6.4(MySQL 설계), 9장(측정), 11장(저장소 구조). 그리고 [phase1-PLAN.md](../PLAN.md) — 이 문서는 그 9장의 "A 기반"에 해당한다. 작업 지침은 [CLAUDE.md](../../../CLAUDE.md).

## Global Constraints

- **개발 환경은 전부 Docker다.** 호스트에 필요한 것은 Docker, make, git뿐이다. cargo, sqlx, k6, jq, node를 호스트에서 직접 실행하지 않는다. 모든 Make 대상은 `docker compose -f infra/docker-compose.yml`을 통해 컨테이너 안에서 실행한다(아래에서 `$(DC)`로 줄여 쓴다). 컨테이너끼리는 서비스 이름으로 통신한다: `mysql:3306`, `api:8080`.
- 디렉터리: 공용 코드는 `backend/common/rust/`, phase 1의 예약 API는 `backend/phase1/rust-axum/`, 프런트엔드는 `frontend/nextjs/`(Part B에서 생성). 공용 워크스페이스는 phase 워크스페이스에 의존하지 않는다. phase 워크스페이스는 공용 크레이트를 경로 의존성(`../../common/rust/crates/domain`)으로 쓴다.
- cargo 명령은 해당 워크스페이스를 작업 디렉터리로 한 dev 컨테이너에서 실행한다: 공용은 `$(DEV_COMMON)`, phase는 `$(DEV_PHASE)`(Task 1). 아래 Task의 `cargo ...` 명령은 그 Task가 다루는 크레이트의 워크스페이스에서 실행한다는 뜻이다.
- DB 스키마는 공용이며 추가만 한다(PLAN.md 8장).
- 그 밖의 디렉터리: `infra/`, `loadtest/`, `scenarios/`, `scripts/`, `docs/`는 저장소 최상위에 둔다.
- Part A에는 Redis, 프런트엔드, 예약 기능을 넣지 않는다. Redis는 phase 1의 Part F, 프런트엔드는 Part B에서 넣는다.
- 모든 테이블에 `complex_id` 컬럼을 둔다.
- 설정값을 코드에 고정하지 않는다: 단지 수, 입주민 수, 강좌·반 수, 정원(기본 15), 1인당 상한(기본 3), 오픈·마감 시각.
- DB 최종 방어선(PLAN.md 6.5)은 반드시 존재한다: 정원 CHECK, `reservations(class_id, user_id)` 유일, `user_round_quota`의 `CHECK (reserved_count <= max_count)`, `user_slots(round_id, user_id, slot_id)` 유일, `reservation_events(event_id)` 유일, `reservation_events(complex_id, user_id, idem_key)` 유일.
- 시각은 모두 UTC로 저장한다(`DATETIME(6)`). 반의 수업 시각은 요일과 **10분** 칸 번호로 표현한다(하루 144칸, `slot_id = day * 144 + block`, 월요일 = 0).
- 가상 단지의 기본 모양은 실제 장애 사례 값이다(PLAN.md 개정 2, 4장): 계정 3,500개, 50반 × 15명 = 750석, 동시 접속 1,500명.
- 부하 테스트는 세 흐름(평소 트래픽, 조회, 예약)을 함께 돌리는 구조로 만든다. Part A에서는 각 흐름의 자리와 지표 구분만 만들고, 실제 요청은 Part B 이후에 채운다.
- 이 계획은 PLAN.md 개정 2 기준이다. 방식 A(Redis 판정)에만 필요한 세대·순서 번호는 스키마에 넣지 않는다.
- sqlx: dev 컨테이너는 `DATABASE_URL`로 MySQL에 붙어 쿼리를 검증한다. 쿼리를 바꾸면 `make sqlx-prepare`로 `.sqlx/`를 갱신해 커밋한다. DB 없이 빌드할 때는 `SQLX_OFFLINE=true`.
- Rust: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` 통과. 요청 처리 경로에서 `unwrap`/`expect` 금지.
- `domain` 크레이트는 입출력 크레이트(sqlx, tokio, axum)에 의존하지 않는다.
- SQL은 sqlx 매크로(`query!`, `query_as!`)로 작성하고 `.sqlx/` 오프라인 데이터를 커밋한다. ORM 금지.
- 주석·문서는 한국어, 식별자는 영어.
- 크레이트 버전은 `cargo add`로 받는 최신 안정판을 쓰고 `Cargo.lock`을 커밋한다.

## Review Focus

1. **비어 있지 않은 DB에 seeder를 다시 실행** — 데이터를 조용히 중복 생성하지 않고, 명확한 오류로 거절하거나 `--reset`으로만 지운다. (Task 5)
2. **잘못된 설정값** — 정원 0, 입주민 0, 한 주에 들어갈 수 없는 수업 시간, 마감이 오픈보다 이른 회차는 DB에 쓰기 전에 설정 검증에서 거절한다. (Task 4, 5)
3. **MySQL이 아직 준비되지 않았을 때 마이그레이션 실행** — `make migrate`가 준비될 때까지 기다린 뒤 실행한다(compose 상태 확인과 `--wait`). 무한 대기는 하지 않는다(60초 제한). (Task 2)
4. **검증 도구의 입력 누락** — 성공 응답 파일이 없거나 비었거나 깨진 줄이 있으면 "위반 없음"으로 통과시키지 않고 입력 오류로 구분해 종료한다. (Task 7)
5. **부하 발생기와 서버의 시계 차이** — k6가 자기 시계로 오픈 시각을 판단하지 않고 서버 시각 API로 보정한다. (Task 8)

## File Structure

```
massive-reservation/
├── .gitignore, .env.example, Makefile
├── backend/
│   ├── rust-toolchain.toml
│   ├── common/rust/                     # 공용 Cargo 워크스페이스
│   │   ├── Cargo.toml, .sqlx/
│   │   ├── migrations/0001_init.sql
│   │   └── crates/
│   │       ├── domain/src/{lib.rs, slot.rs, ids.rs}
│   │       ├── seeder/src/{main.rs, lib.rs, config.rs, generate.rs, insert.rs}
│   │       ├── seeder/tests/seed.rs
│   │       ├── verifier/src/{main.rs, lib.rs, checks.rs, report.rs}
│   │       └── verifier/tests/{schema.rs, checks.rs}
│   └── phase1/rust-axum/                 # phase 1 예약 API 워크스페이스
│       ├── Cargo.toml, .sqlx/
│       └── crates/api/
│           ├── src/{main.rs, lib.rs, config.rs, routes.rs, metrics.rs}
│           └── tests/http.rs
├── frontend/
│   └── nextjs/                          # Part B에서 생성 (지금은 README 한 줄)
├── infra/
│   ├── docker-compose.yml
│   ├── docker/dev.Dockerfile            # Rust 개발·실행용 이미지
│   ├── prometheus/prometheus.yml
│   └── grafana/provisioning/{datasources/prometheus.yml, dashboards/dashboards.yml, dashboards/overview.json}
├── loadtest/
│   ├── lib/arrival.js                   # 도착 시각 모델, 서버 시각 보정
│   └── scenarios/smoke.js
├── scenarios/phase1_base.toml            # 가상 데이터·부하 규모 설정
├── scripts/report.sh
└── docs/reports/phase1/                  # 실행 결과 보고서
```

---

### Task 1: 저장소, 개발 컨테이너, 워크스페이스 뼈대

**Files:**
- Create: `.gitignore`, `Makefile`, `infra/docker-compose.yml`, `infra/docker/dev.Dockerfile`, `backend/rust-toolchain.toml`
- Create (공용): `backend/common/rust/Cargo.toml`, `backend/common/rust/crates/{domain,seeder,verifier}/Cargo.toml`와 각 `src/lib.rs`(빈 모듈), `seeder`·`verifier`의 `src/main.rs`
- Create (phase 1): `backend/phase1/rust-axum/Cargo.toml`, `backend/phase1/rust-axum/crates/api/Cargo.toml`, `src/lib.rs`, `src/main.rs`
- Create: `frontend/nextjs/README.md`(한 줄: Part B에서 생성)

**Interfaces:**
- Produces:
  - 공용 워크스페이스 멤버 `domain`, `seeder`, `verifier`. phase 1 워크스페이스 멤버 `api`(`domain`을 경로 의존성으로 가진다).
  - compose 서비스 `dev`: `dev.Dockerfile`로 빌드, 저장소 전체를 `/workspace`에 마운트, 기본 작업 디렉터리 `/workspace/backend`, 환경 변수 `CARGO_TARGET_DIR=/cargo-target`, 이름 있는 볼륨 `cargo-registry`(`/usr/local/cargo/registry`)와 `cargo-target`(`/cargo-target` — 두 워크스페이스가 함께 써서 의존성 빌드를 공유한다), compose 프로필 `tools`(`up`으로는 뜨지 않고 `run`으로만 실행).
  - Makefile 변수:
    - `PHASE ?= phase1`
    - `DC = docker compose -f infra/docker-compose.yml`
    - `DEV_COMMON = $(DC) run --rm -w /workspace/backend/common/rust dev`
    - `DEV_PHASE = $(DC) run --rm -w /workspace/backend/$(PHASE)/rust-axum dev`
  - Make 대상 `test`, `lint`, `fmt`(각각 공용과 `$(PHASE)` 워크스페이스 둘 다에 대해 실행), `shell-common`, `shell`(`$(PHASE)` 워크스페이스의 bash).

- [ ] **Step 1: `git init`, 기본 브랜치 `main`.** `.gitignore`에 `target/`, `.env`, `node_modules/`, `loadtest/out/`, `.DS_Store`.
- [ ] **Step 2: `dev.Dockerfile`** — 기반 `rust:1.100-bookworm`, `rustup component add rustfmt clippy`, `cargo install sqlx-cli --no-default-features --features mysql,rustls --locked`, apt로 `jq`, `curl`, `default-mysql-client` 설치.
- [ ] **Step 3: `backend/rust-toolchain.toml`** — `channel = "1.100.0"`, components `rustfmt`, `clippy`. (`backend/` 아래 모든 워크스페이스에 적용된다.)
- [ ] **Step 4: 워크스페이스 두 개 작성.** 각 `Cargo.toml`에 `resolver = "3"`, `[workspace.package] edition = "2024"`, `[workspace.lints.clippy] unwrap_used = "deny"`, `expect_used = "deny"`(테스트 코드는 `#[cfg(test)]`·`tests/`에서 허용). 모든 크레이트는 `lints.workspace = true`.
- [ ] **Step 5: Makefile 작성.** `test` = 두 워크스페이스에서 `cargo test --workspace`, `lint` = 두 워크스페이스에서 `cargo fmt --check && cargo clippy --all-targets -- -D warnings`, `fmt` = 두 워크스페이스에서 `cargo fmt`, `sqlx-prepare` = 두 워크스페이스에서 `cargo sqlx prepare --workspace -- --all-targets`(Task 2 이후 동작).
- [ ] **Step 6: 확인.** Run: `make lint && make test` — Expected: 이미지 빌드 후 두 워크스페이스 모두 경고 0, `test result: ok` (테스트 0개). 호스트에 `target/` 디렉터리가 생기지 않는다(볼륨에만 있다).
- [ ] **Step 7: Commit** — `chore: 개발 컨테이너와 워크스페이스 뼈대`

### Task 2: 로컬 인프라 (MySQL)

**Files:**
- Create: `.env.example`
- Modify: `infra/docker-compose.yml`, `Makefile`

**Interfaces:**
- Produces:
  - compose 서비스 `mysql`. `dev` 서비스의 환경 변수 `DATABASE_URL=mysql://root:root@mysql:3306/reservation`.
  - Make 대상 `up`(`$(DC) up -d --wait --wait-timeout 60 mysql`), `down`, `reset`(`$(DC) down -v`), `migrate`(`up`에 의존, `$(DEV_COMMON) sqlx migrate run`), `db`(mysql 클라이언트 접속).
  - 호스트 포트는 `.env`로 바꿀 수 있다: `MYSQL_HOST_PORT`(기본 3306).

- [ ] **Step 1: compose에 `mysql` 추가.** 이미지 `mysql:8.4`, 포트 `${MYSQL_HOST_PORT:-3306}:3306`, `MYSQL_ROOT_PASSWORD=root`, `MYSQL_DATABASE=reservation`, 명령 인자 `--character-set-server=utf8mb4 --collation-server=utf8mb4_0900_ai_ci --default-time-zone=+00:00 --max-connections=2000`, 이름 있는 볼륨 `mysql-data`, `healthcheck`는 `mysqladmin ping -uroot -proot`(간격 2초, 재시도 30).
- [ ] **Step 2: Makefile에 대상 추가.** 모든 대상은 `.env`가 있으면 읽는다.
- [ ] **Step 3: 실패 확인.** `healthcheck` 명령을 일부러 `false`로 바꾸고 Run: `$(DC) up -d --wait --wait-timeout 5 mysql; echo $?` — Expected: 약 5초 뒤 0이 아닌 종료 코드. 확인 후 원복.
- [ ] **Step 4: 성공 확인.** Run: `make up && make db` 에서 `select @@time_zone, @@version;` — Expected: `+00:00`, `8.4.x`.
- [ ] **Step 5: Commit** — `chore: 로컬 MySQL 환경`

### Task 3: 스키마 마이그레이션

**Files:**
- Create: `backend/common/rust/migrations/0001_init.sql`, `backend/common/rust/crates/verifier/tests/schema.rs`(제약 테스트는 DB를 쓰는 크레이트 중 verifier에 둔다)
- Modify: `backend/common/rust/crates/verifier/Cargo.toml` (sqlx `mysql`, `runtime-tokio`, `chrono`, `macros`, `migrate`)

**Interfaces:**
- Produces: 아래 테이블과 컬럼 이름. 이후 모든 Task와 모든 phase가 이 이름을 쓴다.

```sql
-- 모든 id는 BIGINT UNSIGNED AUTO_INCREMENT PRIMARY KEY, 모든 시각은 DATETIME(6) UTC
complexes   (id, name VARCHAR(100), created_at)
users       (id, complex_id, login VARCHAR(64), password_hash VARCHAR(255),
             dong VARCHAR(10), ho VARCHAR(10), name VARCHAR(50), created_at,
             UNIQUE(login), INDEX(complex_id))
courses     (id, complex_id, name VARCHAR(100), INDEX(complex_id))
instructors (id, complex_id, name VARCHAR(50), INDEX(complex_id))
rounds      (id, complex_id, target_month CHAR(7) /* '2026-12' */, open_at, close_at,
             max_per_user INT UNSIGNED, UNIQUE(complex_id, target_month))
classes     (id, complex_id, round_id, course_id, instructor_id,
             days_mask TINYINT UNSIGNED /* bit0=월 … bit6=일 */,
             start_block TINYINT UNSIGNED /* 0..143, 10분 칸 */,
             block_count TINYINT UNSIGNED,
             capacity INT UNSIGNED, reserved INT UNSIGNED DEFAULT 0,
             INDEX(round_id), CHECK (reserved <= capacity), CHECK (capacity > 0))
class_slots (class_id, slot_id SMALLINT UNSIGNED /* day*144+block, 0..1007 */, complex_id,
             PRIMARY KEY(class_id, slot_id))
reservations(id, complex_id, round_id, class_id, user_id,
             status ENUM('CONFIRMED','CANCELLED','REVOKED'),
             last_event_id BINARY(16), created_at, updated_at,
             UNIQUE(class_id, user_id), INDEX(round_id, user_id))
reservation_events (id, complex_id, round_id, class_id, user_id,
             event_id BINARY(16), kind ENUM('CONFIRMED','CANCELLED','REVOKED'),
             idem_key VARCHAR(64) NULL, created_at,
             UNIQUE(event_id),
             UNIQUE(complex_id, user_id, idem_key), INDEX(round_id))
user_round_quota (round_id, user_id, complex_id, reserved_count INT UNSIGNED DEFAULT 0,
             max_count INT UNSIGNED /* rounds.max_per_user 사본 */,
             PRIMARY KEY(round_id, user_id), CHECK (reserved_count <= max_count))
user_slots  (round_id, user_id, slot_id SMALLINT UNSIGNED, complex_id, class_id,
             PRIMARY KEY(round_id, user_id, slot_id))
```

외래 키는 `classes.round_id`, `classes.course_id`, `classes.instructor_id`, `class_slots.class_id`, `rounds.complex_id`, `users.complex_id`에만 건다. `reservations`·`reservation_events`·`user_round_quota`·`user_slots`에는 걸지 않는다(판정·기록 경로의 잠금 범위를 좁게 유지). `reservations`는 (반, 사용자)당 한 행이며, 취소 후 같은 반을 다시 예약하면 같은 행의 `status`와 `last_event_id`를 갱신한다. 이벤트의 순서는 `id` 순서다. MySQL의 유일 인덱스는 NULL을 서로 다른 값으로 보므로, `idem_key`가 NULL인 행은 유일 제약에 걸리지 않는다.

- [ ] **Step 1: 실패하는 테스트 작성** — `schema.rs`, 각각 `#[sqlx::test(migrations = "../../migrations")]`:
  - `duplicate_reservation_is_rejected`: 같은 `(class_id, user_id)` 두 번 삽입 → 두 번째가 MySQL 오류 1062.
  - `duplicate_event_id_is_rejected`: `reservation_events`에 같은 `event_id` 두 번 → 1062.
  - `duplicate_idem_key_is_rejected`: 같은 `(complex_id, user_id, idem_key='k1')` 두 번 → 1062.
  - `null_idem_key_is_allowed_many_times`: `idem_key`가 NULL인 이벤트 두 건 → 둘 다 성공.
  - `overlapping_user_slot_is_rejected`: 같은 `(round_id, user_id, slot_id)` 두 번 → 1062.
  - `reserved_cannot_exceed_capacity`: `capacity=15`인 반을 `reserved=16`으로 갱신 → CHECK 위반 오류 3819.
  - `quota_cannot_exceed_max`: `max_count=3`인 행을 `reserved_count=4`로 갱신 → 3819.
  - `every_table_has_complex_id`: `information_schema.columns`에서 `complex_id`가 없는 테이블은 `complexes`와 `_sqlx_migrations`뿐.
- [ ] **Step 2: 실패 확인.** Run: `cargo test -p verifier --test schema` — Expected: FAIL (마이그레이션 파일 없음).
- [ ] **Step 3: `0001_init.sql` 작성** — 위 정의대로, 엔진 InnoDB.
- [ ] **Step 4: 통과 확인.** Run: 같은 명령 — Expected: 8 passed. 이어서 `make migrate` — Expected: `Applied 1/migrate init`.
- [ ] **Step 5: Commit** — `feat: 초기 스키마와 제약 테스트`

### Task 4: 도메인 타입과 시간 칸 계산

**Files:**
- Create: `backend/common/rust/crates/domain/src/{ids.rs, slot.rs}`
- Modify: `backend/common/rust/crates/domain/src/lib.rs`

**Interfaces:**
- Produces:
  - `ids.rs`: 새 타입 `ComplexId(u64)`, `UserId(u64)`, `ClassId(u64)`, `RoundId(u64)` (`Copy`, `Eq`, `Hash`, serde).
  - `slot.rs`:
    - `pub const BLOCK_MINUTES: u8 = 10;`, `pub const BLOCKS_PER_DAY: u8 = 144;`
    - `pub struct SlotId(pub u16);` (0..1007)
    - `pub struct Schedule { pub days_mask: u8, pub start_block: u8, pub block_count: u8 }`
    - `impl Schedule { pub fn new(days_mask: u8, start_block: u8, block_count: u8) -> Result<Self, ScheduleError>; pub fn slots(&self) -> Vec<SlotId>; pub fn conflicts_with(&self, other: &Schedule) -> bool; }`
    - `pub enum ScheduleError { NoDays, InvalidDayBits, ZeroLength, PastMidnight }`

- [ ] **Step 1: 실패하는 테스트 작성** (`slot.rs` 안 `#[cfg(test)]`):
  - `tue_thu_10am_one_hour`: `Schedule::new(0b0001010, 60, 6)` → `slots()` == `[204..=209, 492..=497]` (화=1 → 144+60, 목=3 → 432+60), 길이 12.
  - `weekdays_daily_9am_one_hour_has_thirty_slots`: `new(0b0011111, 54, 6)` → 길이 30.
  - `same_day_overlapping_blocks_conflict`: `(0b0000001, 60, 6)` 와 `(0b0000001, 63, 6)` → `true`.
  - `ten_fifty_class_overlaps_ten_oclock_class`: 10:50~11:40 `(0b0000001, 65, 5)` 와 10:00~11:00 `(0b0000001, 60, 6)` → `true` (30분 칸이었다면 10:50을 정확히 표현할 수 없던 경우).
  - `adjacent_blocks_do_not_conflict`: `(0b0000001, 60, 6)` 와 `(0b0000001, 66, 6)` → `false`.
  - `different_days_do_not_conflict`: 월 10시와 화 10시 → `false`.
  - 거절: `new(0, 60, 6)` → `NoDays`; `new(0b1000_0000, 60, 6)` → `InvalidDayBits`; `new(1, 60, 0)` → `ZeroLength`; `new(1, 143, 2)` → `PastMidnight`.
- [ ] **Step 2: 실패 확인.** Run: `cargo test -p domain` — Expected: 컴파일 실패.
- [ ] **Step 3: 구현.** `slot_id = day * 144 + block`, day는 월=0.
- [ ] **Step 4: 통과 확인.** Expected: 10 passed. `cargo tree -p domain`에 sqlx·tokio·axum 없음.
- [ ] **Step 5: Commit** — `feat(domain): 시간 칸 계산과 겹침 판정`

### Task 5: 가상 데이터 생성기 (seeder)

**Files:**
- Create: `backend/common/rust/crates/seeder/src/{config.rs, generate.rs, insert.rs}`, `backend/common/rust/crates/seeder/tests/seed.rs`, `scenarios/phase1_base.toml`
- Modify: `backend/common/rust/crates/seeder/src/{main.rs, lib.rs}`, `Makefile`

**Interfaces:**
- Consumes: Task 3 테이블, Task 4 `Schedule`.
- Produces:
  - 설정 파일 형식 (`scenarios/phase1_base.toml`이 기본값을 담는다):
    ```toml
    seed = 42
    complexes = 1
    users_per_complex = 3500        # 실제 사례: 3,500세대 [가정: 세대당 계정 1개]
    courses_per_complex = 40
    classes_per_complex = 50        # 현실 모양: 50반 × 15명 = 750석
    instructors_per_complex = 20
    class_capacity = 15
    max_per_user = 3
    target_month = "2026-12"
    open_at = "2026-11-24T00:00:00Z"
    close_at = "2026-11-30T14:59:59Z"
    password = "test-password"
    ```
  - `pub struct SeedConfig` (위 필드), `impl SeedConfig { pub fn from_path(&Path) -> Result<Self, ConfigError>; pub fn validate(&self) -> Result<(), ConfigError>; }`
  - `pub async fn seed(pool: &MySqlPool, cfg: &SeedConfig, reset: bool) -> Result<SeedSummary, SeedError>`
  - `pub struct SeedSummary { pub complexes: u64, pub users: u64, pub classes: u64, pub class_slots: u64, pub rounds: u64 }`
  - `SeedError::NotEmpty` — `complexes`에 행이 있고 `reset == false`일 때.
  - CLI: `seeder --config <path> [--reset]`, 성공 시 `SeedSummary`를 JSON 한 줄로 출력. Make 대상 `seed` = `$(DEV_COMMON) cargo run --release -p seeder -- --config /workspace/$(SCENARIO) $(SEED_ARGS)`(기본 `SCENARIO=scenarios/phase1_base.toml`).
  - 로그인 이름 규칙: `c{complex_id}_u{n}` (n은 1부터). k6가 이 규칙으로 계정을 만든다.

결정 사항:
- 난수는 `seed`로 초기화한 `StdRng` 하나만 쓴다. 같은 설정이면 같은 데이터가 나온다.
- 비밀번호 해시(argon2id)는 **한 번만** 계산해 모든 가상 사용자에게 같은 값을 넣는다(수천 번 해시하면 시드가 몇 분 걸린다).
- 반의 일정은 세 가지 패턴에서 고른다: 주 2회(화·목), 주 3회(월·수·금), 매일(월~금). 시작 칸은 36~123(06:00~20:30), 길이는 5칸(50분) 또는 6칸(1시간).
- `validate`는 `courses_per_complex > classes_per_complex`이면 거절한다(강좌마다 반이 하나 이상). 반은 강좌들에 고르게 나눈다.
- 시드가 끝나면 예상 경쟁률(`1 − 총 좌석 / 입주민 수`)을 요약에 함께 출력한다: `SeedSummary`에 `pub seats: u64` 추가.
- 삽입은 1,000행 단위 다중 행 INSERT, 전체를 한 트랜잭션으로.
- `--reset`은 Task 3의 모든 테이블을 TRUNCATE한다(외래 키 검사를 끄고).

- [ ] **Step 1: 실패하는 테스트 작성** (`tests/seed.rs`, `#[sqlx::test]`), 설정은 `complexes=2, users_per_complex=100, classes_per_complex=10`:
  - `counts_match_config`: `SeedSummary` == `{complexes: 2, users: 200, classes: 20, rounds: 2, class_slots: (DB의 실제 합과 일치)}`, 모든 반의 `class_slots` 행 수 == `Schedule::slots().len()`.
  - `same_seed_same_data`: 두 번 시드(두 번째는 `reset=true`) 후 `classes`의 `(days_mask, start_block, capacity)` 목록이 동일.
  - `refuses_non_empty_db`: 두 번째 시드를 `reset=false`로 → `Err(SeedError::NotEmpty)`, 행 수 변화 없음.
  - `all_users_can_be_found_by_login_rule`: `c1_u1` … `c1_u100`, `c2_u1` … 존재.
  - `validate_rejects_bad_config` (DB 불필요): `class_capacity=0`, `users_per_complex=0`, `close_at <= open_at`, `target_month="2026-13"`, `courses_per_complex=11 > classes_per_complex=10` 각각 `Err`.
- [ ] **Step 2: 실패 확인.** Run: `cargo test -p seeder` — Expected: 컴파일 실패.
- [ ] **Step 3: 구현.** `generate.rs`는 DB 없이 메모리에서 행을 만들고, `insert.rs`가 삽입한다.
- [ ] **Step 4: 통과 확인.** Expected: 5 passed. 이어서 `make sqlx-prepare` 후 `.sqlx/` 생성 확인.
- [ ] **Step 5: 실제 규모 확인.** Run: `make seed` — Expected: 10초 이내, `{"complexes":1,"users":3500,"classes":50,"seats":750,...}`. 다시 `make seed` — Expected: 종료 코드 1, `database is not empty; pass --reset`.
- [ ] **Step 6: Commit** — `feat(seeder): 설정 기반 가상 데이터 생성`

### Task 6: API 서버 뼈대와 지표

**Files:**
- Create: `backend/phase1/rust-axum/crates/api/src/{config.rs, routes.rs, metrics.rs}`, `backend/phase1/rust-axum/crates/api/tests/http.rs`
- Modify: `backend/phase1/rust-axum/crates/api/src/{main.rs, lib.rs}`, `Makefile`

**Interfaces:**
- Produces:
  - `pub struct AppConfig { pub addr: SocketAddr, pub database_url: String, pub db_max_connections: u32 }` — `AppConfig::from_env()`, 환경 변수 `API_ADDR`, `DATABASE_URL`, `DB_MAX_CONNECTIONS`(기본 50).
  - 통합 테스트의 마이그레이션 경로: `#[sqlx::test(migrations = "../../../../common/rust/migrations")]`.
  - `pub fn build_router(state: AppState) -> axum::Router` (`AppState { pool: MySqlPool, metrics: PrometheusHandle }`)
  - 엔드포인트:
    - `GET /healthz` → 200 `{"status":"ok"}`; DB `SELECT 1` 실패 시 503 `{"status":"degraded"}`
    - `GET /api/v1/time` → 200 `{"server_time_ms": <u64 epoch ms>}`
    - `GET /metrics` → Prometheus 텍스트
  - 지표 이름(이후 단계가 그대로 쓴다):
    - `http_requests_total{method, route, status}` (카운터)
    - `http_request_duration_seconds{method, route}` (히스토그램, 버킷 `0.001, 0.005, 0.01, 0.025, 0.05, 0.1, 0.3, 1, 3`)
    - `reservation_outcomes_total{outcome}` (카운터 — Part A에서는 등록만 하고 증가시키지 않는다)
    - `db_pool_acquire_duration_seconds{pool}` (히스토그램 — 연결을 얻기까지 기다린 시간. Part A에서는 `/healthz`의 `SELECT 1`에서 `pool="default"`로 기록)
    - 모든 HTTP 지표에 `traffic` 라벨을 둔다: 요청 헤더 `X-Traffic-Kind`(`background`, `browse`, `reserve`) 값, 없으면 `other`. 평소 트래픽과 예약 폭주의 지연을 따로 보기 위함이다.
  - `route` 라벨은 실제 경로가 아닌 **경로 패턴**(`MatchedPath`)이다. 일치하는 경로가 없으면 `"unmatched"`.
  - compose 서비스 `api`: `dev` 이미지를 쓰고 작업 디렉터리는 `/workspace/backend/${PHASE:-phase1}/rust-axum`, 명령은 `cargo run --release -p api`, 포트 `${API_HOST_PORT:-8080}:8080`, `mysql`이 healthy일 때 시작, `healthcheck`는 `curl -f localhost:8080/healthz`(시작 유예 300초 — 첫 릴리스 빌드 시간). Make 대상 `api` = `$(DC) up -d --wait api`, `api-logs`, `api-stop`. SIGINT/SIGTERM에 진행 중인 요청을 끝내고 종료.

- [ ] **Step 1: 실패하는 테스트 작성** (`tests/http.rs`, `tower::ServiceExt::oneshot`, `#[sqlx::test]`):
  - `healthz_ok`: 200, 본문 `{"status":"ok"}`.
  - `time_is_close_to_now`: `server_time_ms`와 테스트의 현재 시각 차이 < 1000.
  - `metrics_exposes_request_counter`: `/healthz` 한 번 호출 뒤 `/metrics` 본문에 `http_requests_total{method="GET",route="/healthz",status="200"} 1` 포함.
  - `unknown_path_uses_unmatched_label`: `/nope/123` → 404, `/metrics`에 `route="unmatched"` 포함, `route="/nope/123"` 없음.
  - `healthz_degraded_when_db_down`: 닫힌 풀(`pool.close().await`)로 만든 상태 → 503.
- [ ] **Step 2: 실패 확인.** Run: `cargo test -p api` — Expected: 컴파일 실패.
- [ ] **Step 3: 구현.** 지표 미들웨어는 `axum::middleware::from_fn`으로 작성.
- [ ] **Step 4: 통과 확인.** Expected: 5 passed.
- [ ] **Step 5: 실행 확인.** Run: `make api` 후 `curl -s localhost:8080/api/v1/time` — Expected: `{"server_time_ms":...}`.
- [ ] **Step 6: Commit** — `feat(api): 서버 뼈대, 서버 시각, 지표`

### Task 7: 정합성 검증 도구 (verifier) 첫 버전

**Files:**
- Create: `backend/common/rust/crates/verifier/src/{checks.rs, report.rs}`, `backend/common/rust/crates/verifier/tests/checks.rs`
- Modify: `backend/common/rust/crates/verifier/src/{main.rs, lib.rs}`, `Makefile`

**Interfaces:**
- Consumes: Task 3 테이블.
- Produces:
  - `pub struct Violation { pub check: &'static str, pub complex_id: u64, pub detail: String }`
  - `pub struct Report { pub checked_at_ms: u64, pub confirmed_total: u64, pub revoked_total: u64, pub client_successes: Option<u64>, pub violations: Vec<Violation> }` (serde)
  - `pub async fn run_checks(pool: &MySqlPool, successes: Option<&Path>) -> Result<Report, VerifyError>`
  - `pub enum VerifyError { Db(sqlx::Error), SuccessFileMissing(PathBuf), SuccessFileEmpty(PathBuf), SuccessFileMalformed { line: usize } }`
  - 검사 이름(`check` 값) — `status = 'CONFIRMED'`인 행만 센다:
    - `capacity_exceeded`: 반별 확정 수 > `capacity`
    - `reserved_counter_mismatch`: `classes.reserved` ≠ 반별 확정 수
    - `user_limit_exceeded`: (회차, 사용자)별 확정 수 > `rounds.max_per_user`
    - `time_conflict`: 한 사용자의 확정 반들이 같은 `slot_id`를 공유 (`class_slots` 조인으로 직접 계산 — `user_slots`를 믿지 않는다)
    - `quota_counter_mismatch`: `user_round_quota.reserved_count` ≠ 실제 확정 수
    - `cross_complex_reservation`: 예약의 `complex_id`가 사용자 또는 반의 `complex_id`와 다름
    - `event_log_mismatch`: (반, 사용자)별 `reservation_events`의 마지막 이벤트 종류(`id` 순)가 `reservations.status`와 다름, 또는 이벤트 없이 존재하는 예약 행
    - `lost_confirmation`: 성공 응답 파일에 있는 `(class_id, user_id)`가 DB에 `CONFIRMED`로 없음
  - 성공 응답 파일 형식: JSONL, 한 줄에 `{"class_id": u64, "user_id": u64}`. k6(Part C)가 `CONFIRMED` 응답마다 한 줄 쓴다. 이후 취소한 건은 k6가 기록에서 제외한다.
  - CLI: `verifier [--successes <path>] [--out <report.json>]`. 종료 코드: 위반 없음 0, 위반 있음 2, 입력·DB 오류 1. Make 대상 `verify` = `$(DEV_COMMON) cargo run --release -p verifier -- $(VERIFY_ARGS)`.

- [ ] **Step 1: 실패하는 테스트 작성** (`tests/checks.rs`, `#[sqlx::test]`, 테스트용 최소 데이터를 직접 INSERT하는 도우미 `fixture(pool) -> Ids` 포함: 단지 2, 회차 `max_per_user=3`, 반 `capacity=2`):
  - `clean_db_has_no_violations`: 확정 2건, 카운터 일치 → `violations.is_empty()`, `confirmed_total == 2`.
  - `detects_capacity_exceeded`: `capacity=2`인 반에 확정 3건(`reserved`는 2로 둠) → `capacity_exceeded` 1건과 `reserved_counter_mismatch` 1건.
  - `cancelled_rows_are_not_counted`: 확정 2 + 취소 1 → 위반 없음.
  - `detects_user_limit_exceeded`: 한 사용자 확정 4건 → `user_limit_exceeded`.
  - `detects_time_conflict`: 같은 `slot_id`를 가진 두 반을 한 사용자가 확정 → `time_conflict`.
  - `detects_cross_complex`: 단지 1 사용자가 단지 2의 반을 확정 → `cross_complex_reservation`.
  - `detects_lost_confirmation`: 성공 파일 3줄, DB 확정 2건 → `lost_confirmation` 1건, `client_successes == Some(3)`.
  - `detects_event_log_mismatch`: 마지막 이벤트가 `CANCELLED`인데 `reservations.status = 'CONFIRMED'` → `event_log_mismatch` 1건.
  - `counts_revoked`: `REVOKED` 1건 → `revoked_total == 1`, 위반 없음.
  - 도우미 `fixture`는 예약을 넣을 때 `reservation_events`와 `user_round_quota`도 일관되게 넣는다(그래야 `clean_db_has_no_violations`가 성립한다).
  - 입력 오류: 없는 경로 → `SuccessFileMissing`; 0바이트 파일 → `SuccessFileEmpty`; 둘째 줄이 `not json` → `SuccessFileMalformed { line: 2 }`.
- [ ] **Step 2: 실패 확인.** Run: `cargo test -p verifier --test checks` — Expected: 컴파일 실패.
- [ ] **Step 3: 구현.** 검사마다 집계 SQL 하나. `lost_confirmation`은 파일을 임시 테이블에 넣고 LEFT JOIN으로 계산한다(10만 줄에서도 한 번의 쿼리).
- [ ] **Step 4: 통과 확인.** Expected: 12 passed. `make sqlx-prepare`로 갱신.
- [ ] **Step 5: 실행 확인.** 시드된 DB에서 Run: `make verify` — Expected: 종료 코드 0, `"violations":[]`, `"confirmed_total":0`.
- [ ] **Step 6: Commit** — `feat(verifier): 정합성 검증 도구 첫 버전`

### Task 8: 부하 테스트 골격 (k6)

**Files:**
- Create: `loadtest/lib/arrival.js`, `loadtest/scenarios/smoke.js`
- Modify: `infra/docker-compose.yml`, `Makefile`

**Interfaces:**
- Consumes: `GET /api/v1/time` (Task 6), 로그인 이름 규칙 (Task 5).
- Produces:
  - `arrival.js`:
    - `export function serverOffsetMs(baseUrl)` — `/api/v1/time`을 5회 호출해 `(서버 시각 − 요청 왕복의 중간 시각)`의 중앙값을 반환.
    - `export function arrivalDelayMs(rand)` — PLAN.md 4장의 도착 모델: `rand < 0.7`이면 `[0, 1000)` 균등, 아니면 `[1000, 11000)` 균등.
    - `export function waitUntilOpen(openAtMs, offsetMs, delayMs)` — 서버 시각 기준 `openAtMs + delayMs`까지 잔다.
    - `export function loginName(complexId, n)` — `` `c${complexId}_u${n}` ``.
  - 환경 변수: `BASE_URL`(기본 `http://api:8080`), `USERS`(기본 1500 — 동시 접속자), `COMPLEXES`(기본 1), `OPEN_IN_SEC`(기본 10 — 테스트 시작 후 몇 초 뒤를 오픈 시각으로 삼을지), `BG_RPS`(기본 50 — 평소 트래픽의 초당 요청 수 [가정]), `BROWSE_INTERVAL_SEC`(기본 5).
  - 시나리오 구조(Part C가 `// 예약 시도` 자리만 채운다): 실행기 `per-vu-iterations`, `vus = USERS`, `iterations = 1`. `setup()`에서 오프셋과 오픈 시각 계산 → 각 VU가 자기 도착 시각까지 대기 → Part A에서는 `/api/v1/time` 한 번 호출.
  - 세 흐름을 k6 시나리오 세 개로 나눈다. 각 요청에 `X-Traffic-Kind` 헤더와 k6 태그 `traffic`을 붙인다.
    - `background`: 실행기 `constant-arrival-rate`, 초당 `BG_RPS`건, 테스트 내내. Part A에서는 `/healthz` 호출(Part B 이후에 평소 기능 API로 교체).
    - `browse`: 접속자마다 `BROWSE_INTERVAL_SEC` 간격으로 조회. Part A에서는 `/api/v1/time` 호출(Part B 이후에 잔여석 조회로 교체).
    - `reserve`: 위의 `per-vu-iterations` 시나리오.
  - 사용자 지표: `send_lag_ms`(Trend) — 예약 첫 요청의 예정 시각과 실제 전송 시각의 차이. 부하 발생기가 밀리면 이 값이 커지므로 보고서에 함께 적는다.
  - 임계값: `http_req_failed: ['rate<0.001']`, `http_req_duration{traffic:background}: ['p(99)<200']`, `send_lag_ms: ['p(99)<100']`, `dropped_iterations: ['count==0']`.
  - compose 서비스 `k6`: 이미지 `grafana/k6`, `./loadtest`를 `/loadtest`에 마운트, 프로필 `tools`. Make 대상 `loadtest` = `$(DC) run --rm -e USERS -e COMPLEXES -e OPEN_IN_SEC k6 run --summary-export /loadtest/out/summary.json /loadtest/scenarios/$(SCENARIO_JS)`(기본 `SCENARIO_JS=smoke.js`).
  - 산출물: `loadtest/out/summary.json`.

- [ ] **Step 1: 도착 모델 자체 검사 작성.** `smoke.js`의 `setup()`에서 `arrivalDelayMs`를 10,000번 호출해 1초 미만 비율이 0.68~0.72, 최댓값 < 11000이 아니면 `throw`. (k6에는 별도 단위 테스트 실행기가 없으므로 setup에서 검사한다.)
- [ ] **Step 2: 실패 확인.** `arrivalDelayMs`를 `() => 0`으로 둔 채 Run: `make loadtest USERS=10` — Expected: setup 예외로 실패.
- [ ] **Step 3: 구현.**
- [ ] **Step 4: 통과 확인.** API를 띄우고 Run: `make loadtest` — Expected: `reserve` 흐름의 요청 1,500건, `background`와 `browse` 흐름의 요청이 태그별로 집계됨, `http_req_failed` 0%, 모든 임계값 통과, `loadtest/out/summary.json` 생성.
- [ ] **Step 5: 시계 보정 확인.** `serverOffsetMs`가 반환한 값을 setup에서 로그로 출력하고, 로컬에서 절댓값이 50ms 미만인지 확인.
- [ ] **Step 6: Commit** — `feat(loadtest): k6 도착 모델과 시나리오 골격`

### Task 9: 관측 환경 (Prometheus, Grafana)

**Files:**
- Create: `infra/prometheus/prometheus.yml`, `infra/grafana/provisioning/datasources/prometheus.yml`, `infra/grafana/provisioning/dashboards/{dashboards.yml, overview.json}`
- Modify: `infra/docker-compose.yml`

**Interfaces:**
- Consumes: Task 6 지표 이름.
- Produces: Prometheus `localhost:9090`(수집 간격 1초, 대상 `api:8080`과 `mysqld-exporter:9104`), Grafana `localhost:3001`(익명 열람 허용, 대시보드 "Reservation Overview" 자동 등록). compose 서비스 `prometheus`, `grafana`, `mysqld-exporter`(이미지 `prom/mysqld-exporter`).

대시보드 패널(이 여덟 개): 초당 요청 수(`traffic`별), 응답 시간 p50·p99(`traffic`별), 연결을 얻기까지 기다린 시간 p99(`pool`별), 응답 시간 p50·p99(경로별), 상태 코드별 비율, `reservation_outcomes_total` 종류별 초당 건수, MySQL 연결 수(`mysql_global_status_threads_connected`), MySQL 초당 쿼리 수.

- [ ] **Step 1: 설정 파일 작성과 compose 추가.** 수집 간격을 1초로 두는 이유: 오픈 직후 폭주가 수 초 안에 끝나므로 기본 15초로는 보이지 않는다.
- [ ] **Step 2: 수집 확인.** `make up`, `make api`, `make loadtest USERS=200` 뒤 Run: `curl -s 'localhost:9090/api/v1/query?query=sum(http_requests_total)'` — Expected: 값 ≥ 200.
- [ ] **Step 3: 대상 상태 확인.** Run: `curl -s localhost:9090/api/v1/targets | grep -o '"health":"[a-z]*"'` — Expected: `"health":"up"` 두 줄.
- [ ] **Step 4: 대시보드 확인.** Run: `curl -s 'localhost:3001/api/search?query=Reservation'` — Expected: 제목 `Reservation Overview` 한 건. 브라우저로 열어 여덟 패널에 데이터가 그려지는지 확인.
- [ ] **Step 5: Commit** — `feat(infra): Prometheus와 Grafana 대시보드`

### Task 10: 한 번에 실행하기와 기반 보고서

**Files:**
- Create: `scripts/report.sh`, `docs/reports/phase1/smoke.md`(스크립트가 생성)
- Modify: `Makefile`, `CLAUDE.md`("현재 상태"와 "명령" 절)

**Interfaces:**
- Consumes: 앞선 모든 Make 대상, `loadtest/out/summary.json`, verifier 보고서.
- Produces:
  - `make smoke` = `up` → `migrate` → `seed --reset` → `api`(compose 서비스로 시작, healthy가 될 때까지 대기) → `loadtest` → `verify --out loadtest/out/verify.json` → `report.sh phase1 smoke` → `api-stop`. 어느 단계든 실패하면 `api-stop`을 실행하고 0이 아닌 코드로 끝난다.
  - `scripts/report.sh <phase> <name>` — dev 컨테이너 안에서 실행(`$(DEV_COMMON) /workspace/scripts/report.sh`)하며 `docs/reports/<phase>/<name>.md` 작성. git 커밋은 Makefile이 호스트에서 구해 환경 변수 `GIT_COMMIT`으로 넘긴다. 내용: 실행 시각(UTC), git 커밋, 시나리오 설정 전문, 부하 발생기와 서버가 같은 장비인지 여부, Docker에 할당된 CPU 수와 메모리(`nproc`, `/proc/meminfo`), k6 요약(요청 수, 실패율, `http_req_duration` p50·p95·p99), verifier 결과(확정 수, 위반 목록), 통과 여부.

- [ ] **Step 1: 스크립트와 `smoke` 대상 작성.** `jq`로 두 JSON을 읽는다.
- [ ] **Step 2: 깨끗한 상태에서 전체 실행.** Run: `make reset && make smoke` — Expected: 종료 코드 0, `docs/reports/phase1/smoke.md` 생성, 보고서에 요청 실패율 0%, 위반 0건, "같은 장비에서 실행" 표시.
- [ ] **Step 3: 실패 전파 확인.** DB에 정원 초과 행을 직접 넣은 뒤(`UPDATE`가 아니라 확정 예약 16건 삽입) Run: `make verify; echo $?` — Expected: `2`. 확인 후 `make seed --reset` 상당의 명령으로 원복.
- [ ] **Step 4: CLAUDE.md 갱신.** "현재 상태"를 `phase 1 Part A 완료, Part B 시작 전`으로, "명령" 절을 실제 Make 대상(`up`, `down`, `reset`, `migrate`, `seed`, `api`, `test`, `lint`, `loadtest`, `verify`, `smoke`)과 한 줄 설명으로 채운다.
- [ ] **Step 5: 전체 확인.** Run: `make lint && make test` — Expected: 경고 0, 전부 통과.
- [ ] **Step 6: Commit** — `feat: make smoke 한 번에 실행과 보고서`

---

## Part A 완료 기준

`make reset && make smoke` 한 번으로 환경이 뜨고, 가상 데이터가 들어가고, 부하 테스트와 정합성 검증이 돌고, `docs/reports/phase1/smoke.md`가 만들어진다.

## 이 계획에 없는 것 (Part B 이후)

로그인, 예약·취소 API, 프런트엔드, 관리자 화면, k6의 실제 예약 시나리오와 성공 응답 파일 기록.
