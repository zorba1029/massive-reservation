# CLAUDE.md

이 저장소에서 작업할 때 따르는 지침. 설계의 전체 내용과 근거는 [PLAN.md](PLAN.md)(개정 3)에 있다. 작업 전에 맨 앞의 "개정 3의 요지"와 해당 단계 부분을 읽는다. 각 규칙 끝의 `(§n)`은 PLAN.md의 절 번호다. 둘이 어긋나면 PLAN.md가 기준이고, 이 파일을 고친다.

## 프로젝트 한 줄 요약

정해진 시각에 열리는 선착순 강좌 예약을 여러 아파트 단지에 동시에 서비스할 때, **규모에 맞는 구조**가 무엇인지를 만들어 보고 재서 찾는다. 사용자의 대기와 장애 가능성을 줄이는 것이 목표다. 학습·실험 프로젝트이며, 성공하면 실제 서비스(400여 개 단지, 가입자 15~20만 → 내년 30만 → 300만 목표)에 제안한다. 산출물은 시스템과 함께 **단계별 구조 설계서와 그 측정 근거**다.

## 단계 구성 (개정 3, 2026-11-20)

단계는 **기술**로 나눈다. 세 phase를 같은 부하로 재서 비교한다.

| phase | 쓰는 기술 | 답하려는 질문 |
|---|---|---|
| 1 | DB만 (전통적인 방법) | DB만으로 어디까지 되는가. DB 설계, 쿼리, 백엔드를 어떤 구조로 해야 하는가 |
| 2 | DB + Redis | Redis를 더하면 무엇이 얼마나 나아지는가. 어느 규모부터 필요한가 |
| 3 | DB + Redis + Kafka | Kafka를 더하면 무엇이 달라지는가. 필요한 규모가 있는가 |

- **충분한 기술만 쓴다.** 필요가 측정으로 입증되지 않은 기술은 "이 규모까지는 필요 없다"가 결론이다. Kafka도 phase 3에서 실험한 뒤 필요 여부를 판단한다.
- **예약 기능 자체에 집중한다.** 운영 서비스의 다른 기능과 배치 작업은 분석하지 않는다. 운영 장애를 똑같이 재현하는 것은 목적이 아니다.
- **phase는 짧게 한다.** 본질(DB 설계, 쿼리, 백엔드 구조와 그 근거)에 필요한 것만 만든다.
- **부하 사다리**(모든 phase가 같이 쓴다): ① 단지 1개 × 1,500명(실제 사례), ② 단지 6개 × 1,500명(내년 목표), ③ 한 단지에 몰리는 극한, ④ 단지 수를 늘려 가는 극한. 최종 목표는 가입자 300만 명, 동시 30만 명이다.
- 각 phase의 끝에 **구조 설계서**(`phaseN/notes/design-guide.md`)와 그 구조가 감당하는 **상한**을 남긴다.
- 각 Part의 마무리 커밋에 `phaseN-part-x` 태그를 붙인다(설명 포함. 사용자 확인 후, 또는 사용자가 직접).

## 현재 상태

- **현재 단계: phase 1 Part C(부하 시나리오 완성과 첫 측정) 완료, Part D(DB만 쓰는 구조의 상한과 구조별 비용) 시작 전.**
- 지금 되는 것: 로그인, 강좌 목록과 잔여석, 예약·취소, 내 예약, 평소 기능, 관리 기능, 화면. 판정은 MySQL 트랜잭션(구성 L1)이다. 동시 처리 상한, 조회 보관, 연결 풀 분리는 아직 없다(Part E). Redis는 phase 2에서 넣는다.
- 측정: `make measure` 한 명령으로 가상 데이터 → 부하(오픈 폭주 시나리오) → 정합성 검증 → 서버 지표 → 보고서가 나온다. L1의 1,500명 첫 측정 결과는 [phase1/notes/reports/l1-1500.md](phase1/notes/reports/l1-1500.md)에 있다.
- phase 1의 남은 부분은 D(상한과 구조별 비용)와 E(보호 장치와 설계서) 둘이다. [phase1/notes/PLAN.md](phase1/notes/PLAN.md) 9장에 있다. 각 부분을 시작할 때 작업 단위 계획을 따로 쓴다.
- 단계가 바뀌면 이 항목과 아래 "명령" 절을 갱신한다.

## 작업 방식: 진행 전에 사용자의 확인을 받는다

이 프로젝트의 결정은 사용자가 내린다. 아래 규칙은 다른 어떤 작업 지침보다 우선한다.

- **의견·질문·관찰은 진행 지시가 아니다.** 사용자가 "~하되, ~던데", "~는 어떻게 생각하나요?", "~가 좋을 수도 있을 것 같은데"처럼 말하면 실행하지 않는다. 선택지와 판단을 설명하고, 무엇을 바꿀지 구체적으로 적은 뒤 진행 여부를 묻고 멈춘다. "진행해 주세요", "구현 시작", "반영해 주세요" 같은 명시적인 지시가 있을 때만 고친다.
- **중요한 쓰기 작업은 실행 직전에 따로 확인을 받는다.** 다른 항목과 한 목록으로 묶어 한꺼번에 승인받지 않는다. 또는 실행하지 않고 명령을 안내해 사용자가 직접 하게 한다.

| 작업 | 처리 방식 |
|---|---|
| `git commit` | 변경 목록과 커밋 메시지를 보여 주고 확인받은 뒤 실행하거나, 명령을 안내한다 |
| `git push` | 실행하지 않는다. 명령만 안내한다 |
| DB 데이터 삭제·초기화 (`make reset`, `make seed SEED_ARGS=--reset`, `make e2e`, `make smoke`, `make measure`) | 무엇이 지워지는지 알리고 확인받은 뒤 실행한다 |
| 파일·폴더의 삭제와 이동 | 대상 목록을 보여 주고 확인받은 뒤 실행한다 |
| 이미 적용된 마이그레이션 파일 수정 | 수정안을 보여 주고 확인받은 뒤 실행한다 |
| Docker 볼륨 삭제 | 확인받은 뒤 실행한다 |

- 확인 없이 해도 되는 것: 조회와 읽기, 테스트 실행(자체 테스트 DB를 쓰는 `make test`, `make lint`), 사용자가 승인한 계획 안에서의 코드 작성.
- 확인을 요청할 때는 "무엇을, 어디에, 되돌릴 수 있는지"를 적는다.

## 저장소 구조: phase는 독립된 프로젝트다 (§8, §11)

```
massive-reservation/
├── PLAN.md, CLAUDE.md, discuss.md, Makefile(phase 폴더로 넘기는 얇은 파일)
├── docs/                    전체 계획, phase 2·3 초안, 보관 문서
├── shared/                  모든 phase가 같은 잣대로 쓰는 것
│   ├── loadtest/            k6 부하 시나리오
│   ├── scripts/report.sh    보고서 작성
│   └── docker/              개발용 이미지
└── phase1/                   phase 하나가 프로젝트 하나
    ├── Makefile, docker-compose.yml
    ├── backend/rust-axum/   Cargo 워크스페이스: domain, api, seeder, verifier
    ├── backend/migrations/  이 phase의 DB 스키마
    ├── frontend/nextjs/     이 phase의 화면
    ├── infra/               Prometheus, Grafana 설정
    ├── scenarios/           가상 데이터 설정
    ├── scripts/             이 phase의 확인 스크립트(e2e)
    ├── notes/                이 phase의 계획(PLAN.md, plans/)과 보고서(reports/)
    ├── data/mysql/          DB 데이터 (git에 넣지 않는다)
    └── out/                 부하 테스트·검증 산출물 (git에 넣지 않는다)
```

- **다음 phase는 앞 phase 폴더를 통째로 복사해 시작한다**(`data/`, `out/`, `node_modules` 제외). 폴더 이름만 `phase2`로 바꾸면 Docker 프로젝트 이름(`massive-reservation-phase2`)과 호스트 포트(+100)가 따라온다. 그 뒤 시나리오 파일 이름 등 `phase1`이 들어간 곳을 고친다.
- **phase끼리는 아무것도 공유하지 않는다**: 코드, DB 스키마(마이그레이션), DB 데이터, 화면, 실행 설정이 모두 phase 안에 있다. 그래서 phase마다 스키마를 자유롭게 바꿀 수 있고, 여러 phase를 나란히 띄워 비교할 수 있다.
- **`shared/`만 예외다.** 부하 시나리오와 보고서 형식은 모든 phase를 같은 잣대로 재기 위해 함께 쓴다. `shared/`를 고칠 때는 이전 phase가 여전히 같은 방식으로 측정되는지 확인한다. phase마다 달라야 하는 시나리오는 `shared/loadtest/scenarios/`에 파일을 따로 둔다.
- **완료된 phase의 코드는 고치지 않는다.** 버그를 발견하면 보고서에 기록하고, 측정 결과에 영향을 주는 경우에만 고친 뒤 다시 측정한다. 개선은 다음 phase 폴더에서 한다.
- **정합성 검증 도구는 phase마다 복사되지만 검사 항목은 같아야 한다.** 스키마가 달라져 구현이 바뀌더라도, 검사 이름과 뜻(정원, 중복, 상한, 시간 겹침, 이벤트 기록 일치 등)은 유지한다. 검사를 빼면 phase 간 비교가 무너진다.
- **한 phase 안의 구성 비교(phase 1의 판정 방식, 연결 풀 구성 등)는 폴더를 나누지 않고 설정으로 켜고 끈다.**
- **phase 폴더를 추가하거나 Cargo 워크스페이스를 옮기면 편집기 설정도 고친다.** rust-analyzer는 깊은 곳의 `Cargo.toml`을 스스로 찾지 못하므로 `.vscode/settings.json`의 `linkedProjects`에 경로를 적어 둔다(RustRover는 Cargo 도구 창에서 프로젝트를 연결한다). 편집기 분석은 DB 없이 `.sqlx/` 오프라인 데이터로 돈다(`SQLX_OFFLINE=true`).

## 문서 지도

| 문서 | 내용 |
|---|---|
| [PLAN.md](PLAN.md) | 전체 지도: 배경, 목표, 불변 조건, 구조, 세 단계의 개요 |
| [phase1/notes/PLAN.md](phase1/notes/PLAN.md) | phase 1: DB만 쓰는 구조의 설계와 상한 |
| [phase1/notes/plans/part-a-foundation.md](phase1/notes/plans/part-a-foundation.md) | phase 1 Part A(기반)의 작업 단위 계획 (완료) |
| [phase1/notes/plans/part-b-features.md](phase1/notes/plans/part-b-features.md) | phase 1 Part B(예약 기능과 L1)의 작업 단위 계획 (완료) |
| [phase1/notes/plans/part-c-loadtest.md](phase1/notes/plans/part-c-loadtest.md) | phase 1 Part C(부하 시나리오 완성과 첫 측정)의 작업 단위 계획 (완료) |
| `phase1/notes/reports/` | phase 1의 측정 보고서와 화면 확인 기록. L1 1,500명 첫 측정의 관찰은 `l1-1500.md` |
| [phase1/notes/plans/part-d-baseline-l0.md](phase1/notes/plans/part-d-baseline-l0.md) | phase 1 Part D(DB만 쓰는 구조의 상한과 구조별 비용)의 작업 단위 계획 |
| [docs/plans/phase2-PLAN.md](docs/plans/phase2-PLAN.md) | phase 2: DB + Redis (개요. phase 2를 시작하면 `phase2/notes/PLAN.md`로 옮겨 다시 쓴다) |
| [docs/plans/phase3-PLAN.md](docs/plans/phase3-PLAN.md) | phase 3: DB + Redis + Kafka (개요) |
| [docs/archive/PLAN-rev1.md](docs/archive/PLAN-rev1.md) | 이전 설계. Redis 판정 방식(방식 A)의 상세 설계로만 쓴다 |
| [discuss.md](discuss.md) | 외부 검토 논의 |

Part A·B의 작업 단위 계획은 작성 당시의 경로(`backend/phase1/…`, `frontend/nextjs/…`)를 쓴다. 지금의 경로는 위 구조를 따른다.

## 기술 스택

- 프런트엔드: Next.js 16 (App Router), TypeScript, Vitest — `phase1/frontend/nextjs/`. 이 버전은 이전 버전과 다른 점이 많다. 코드를 쓰기 전에 그 폴더의 `AGENTS.md` 안내대로 `node_modules/next/dist/docs/`의 해당 문서를 읽는다.
- 백엔드: Rust, Axum, Tokio, sqlx — `phase1/backend/rust-axum/` (크레이트: `domain` 순수 규칙, `api` 예약 API, `seeder` 가상 데이터, `verifier` 정합성 검증)
- 저장소: MySQL 8.4. Redis는 phase 2에서 넣는다(단일 노드로 시작).
- 부하 테스트: k6 — `shared/loadtest/`
- 개발 환경: 전부 Docker Compose — `phase1/docker-compose.yml`
- Kafka는 phase 3에서 실험하고 필요 여부를 판단한다. Redis Cluster는 측정으로 필요가 입증될 때만 넣는다. (§7)

## 개발 환경 규칙

- **모든 것을 Docker 안에서 실행한다.** cargo, sqlx, node, k6 등을 호스트에서 직접 실행하지 않는다. 호스트에는 Docker, make, git만 필요하다. (§11)
- 작업은 Make 대상으로 실행한다. 저장소 최상위에서 `make <대상> PHASE=phase1`(기본 phase1)이나, phase 폴더 안에서 `make <대상>`. 새 도구가 필요하면 호스트에 설치하지 말고 이미지나 compose 서비스에 추가한다.
- `docker compose`를 직접 쓰지 않는다. 프로젝트 이름과 포트를 Makefile이 정해서 넘기기 때문이다.
- 컨테이너끼리는 서비스 이름으로 통신한다(`mysql:3306`, `api:8080`).
- 소스 코드는 `phaseN/backend/rust-axum/`, `phaseN/frontend/nextjs/` 안에만 둔다. `phaseN/backend/`, `phaseN/frontend/` 아래에는 개발 노트(`notes/`)나 실험용 디렉터리를 자유롭게 둘 수 있다.
- **DB 데이터는 `phaseN/data/mysql/`에 있다**(프로젝트 폴더 안의 바인드 마운트). macOS에서는 Docker 전용 볼륨보다 디스크 쓰기가 느릴 수 있으므로, 보고서에 이 조건을 적고 수치는 구성 간 비교용으로만 쓴다.
- Rust 빌드 산출물(`target/`)과 cargo 레지스트리는 이름 있는 Docker 볼륨에 두고 모든 phase가 함께 쓴다(macOS에서 바인드 마운트 빌드는 매우 느리다).
- sqlx: 쿼리를 바꾸면 DB를 띄운 상태에서 `make sqlx-prepare`로 `.sqlx/`를 갱신해 함께 커밋한다. DB 없이 빌드하는 곳은 `SQLX_OFFLINE=true`.
- 마이그레이션은 `phaseN/backend/migrations/`에 있다. 이미 적용한 파일을 고쳤으면 `make reset` 후 다시 적용한다.

## 절대 깨면 안 되는 것 (불변 조건, §2)

1. 반의 확정 예약 수는 정원을 넘지 않는다.
2. 같은 사람이 같은 반을 두 번 예약할 수 없다. 1인당 상한과 시간 겹침 규칙을 지킨다.
3. 사용자에게 성공을 응답한 예약은 유실되거나 번복되지 않는다.
4. 한 단지의 예약 폭주가 다른 단지의 예약에 번지지 않는다.
5. 예약 폭주가 평소 서비스(예약과 무관한 기능)에 번지지 않는다.

예약·취소 경로를 건드리는 변경은 동시 실행 테스트와 정합성 검증 도구(`verifier`)로 이 조건을 확인한 뒤에만 완료로 본다.

## 아키텍처 규칙

- **phase 1은 DB만 쓴다.** 아래 규칙 가운데 Redis에 관한 것(입장 토큰, Redis 키, Redis 장애)은 phase 2부터 적용한다.
- **phase 2의 기본 구조는 문지기 구조다** (§5, §6): MySQL이 판정하고, 그 앞에서 Redis 입장 토큰과 동시 처리 상한으로 거른다. Redis 판정 방식(방식 A)은 phase 2의 비교 실험용(`phase2/backend/rust-axum-redis-judge/`)이며, 요청 없이 기본 경로에 넣지 않는다.
- **DB가 진실이고 토큰은 근사값이다** (§6.2): Redis의 값으로 예약을 확정하지 않는다. 토큰이 틀려도 불변 조건이 깨지지 않아야 한다. 토큰은 주기적으로 DB 기준으로 다시 맞춘다.
- **판정은 원자적으로** (§6.1): 멱등 키 확인, 오픈 여부, 정원·중복·상한·시간 겹침 확인, 기록은 하나의 MySQL 트랜잭션이다. 좌석은 조건부 갱신(`reserved < capacity`)의 영향 행 수로 판정한다. "읽고 → 판단하고 → 쓰는" 코드를 애플리케이션에서 나누어 작성하지 않는다.
- **잠금 순서** (phase1/notes/plans/part-b-features.md): 모든 판정 트랜잭션은 `classes` → `reservations` → `user_round_quota` → `user_slots` → `reservation_events` 순서로 잠근다. 없는 행을 잠금 읽기(`FOR UPDATE`)로 먼저 찾지 않는다(색인의 빈 구간이 잠겨 다른 반의 요청과 교착한다). 먼저 넣어 보고 중복이면 읽는다.
- **멱등 키** : 같은 키의 재요청은, 그 키의 이벤트가 예약의 현재 상태(`reservations.last_event_id`)일 때만 이전 결과를 돌려준다. 아니면 `IDEMPOTENCY_KEY_REUSED`. 클라이언트는 작업마다 새 키를 만들고, 같은 작업을 다시 보낼 때만 같은 키를 쓴다. 판정에 들어간 뒤 거절할 때는 같은 키의 확정이 먼저 커밋됐는지 다시 확인한다.
- **판정 코드를 고치면** 동시 실행 테스트를 반복해서 돌린다: `make shell`에서 `cargo test -p api --test judge_concurrency -- --test-threads=1`을 20회.
- **시간 초과는 "실패"가 아니라 "모름"이다** (§6.1): 결과를 확인하지 못한 요청의 토큰은 돌려주지 않고 `UNKNOWN`을 응답한다. 업무상 거절일 때만 토큰을 돌려준다. 취소는 커밋된 뒤에 토큰을 돌려준다.
- **연결 풀 앞에서 무한정 기다리게 하지 않는다** (§6.1): 단지별 동시 처리 상한을 넘으면 정해진 시간만 기다리게 하고 `BUSY`로 거절한다.
- **칸막이** (§6.3): 예약 경로는 전용 DB 연결 풀을 쓰고 상한을 고정한다. `인스턴스 수 × 풀 크기`의 합은 DB 최대 연결 수를 넘지 않는다. 조회(목록, 잔여석)는 캐시로 제공하고 주 DB에 직접 닿지 않게 한다.
- **Redis 장애 시에도 무제한으로 DB에 흘려보내지 않는다** (§6.2): "동시 처리 상한 + DB 판정"으로 낮춰 운영한다.
- **자동 확장에 기대지 않는다** (§6.3): 오픈 시각은 미리 알 수 있으므로 일정에 맞춘 사전 증설을 전제로 설계한다.
- **오픈 여부의 최종 판정은 DB 시계로** (§3): 트랜잭션 안의 `NOW(6)`. 클라이언트가 보낸 시각은 믿지 않는다.
- **단지 격리**: 모든 테이블에 `complex_id`, 모든 Redis 키에 단지 해시 태그(`{c:<id>}:...`), 동시 처리 상한은 단지별.
- **API 서버는 무상태**: 서버 메모리에 사용자별 상태를 두지 않는다(짧은 캐시와 동시 처리 계수는 예외).
- **Next.js는 예약 경로에 끼지 않는다**: 브라우저가 예약 API를 직접 호출한다.
- **설정값을 코드에 고정하지 않는다**: 정원, 1인당 상한, 오픈·마감 시각, 동시 처리 상한, 대기 상한, 토큰 맞추기 주기, 속도 제한 값, 부하 모델의 비율.
- **DB 최종 방어선은 제거하지 않는다** (§6.4): 정원 CHECK, (반, 사용자) 유일, 상한 CHECK, 시간 칸 유일, 멱등 키 유일. `reservations`는 (반, 사용자)당 한 행이고 취소 후 재예약은 같은 행을 갱신한다.
- **테이블에는 문자 집합과 정렬을 명시한다**: 모든 `CREATE TABLE`에 `DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_0900_ai_ci`를 적는다. 서버의 기본값에 기대지 않기 위함이다. 정렬 방식을 바꾸려면 먼저 사용자의 확인을 받는다.
- **멱등 키는 대소문자를 구분한다**: `reservation_events.idem_key` 컬럼만 `ascii_bin` 정렬을 쓴다. `Key-A`와 `key-a`는 서로 다른 키다.
- **시간 칸은 10분 단위** (§3): 하루 144칸, `slot_id = day * 144 + block`, 월요일 = 0.

## 실험 규칙

- **한 번에 하나만 바꾼다** (phase1/notes/PLAN.md 5장): 권장 구조(L1), 보호 장치(L2~L4), 비교 대상으로 넣는 구조적 선택은 설정으로 켜고 끌 수 있게 만들어, 같은 부하로 구성 간 비교가 가능해야 한다.
- **비교 대상으로 넣는 구조적 선택**(세고 나서 넣기, 외부 호출 중 연결 점유, 반마다 세는 조회. 모두 켠 것이 L0)은 비용을 재려고 일부러 나쁘게 만든 경로이므로 "고치지" 않는다. 운영 시스템을 본 것이 아니라 가정이므로 `[가정]`으로 표시하고, "운영 장애의 원인"이라고 말하지 않는다. 어느 구성도 불변 조건 1~2는 지켜야 한다.
- **세 phase를 같은 부하 사다리로 잰다.** 부하 시나리오(`shared/loadtest/`)를 phase마다 다르게 고치지 않는다.
- **무너지는 것은 실패가 아니라 결과다.** 상한을 찾는 측정에서 서버가 시간 초과를 내는 실행은 유효하다. 무효인 것은 부하 발생기가 제 몫을 못 한 실행과 정합성이 깨진 실행뿐이다.
- **부하 테스트는 세 흐름을 함께 돌린다** (§4): 평소 트래픽, 조회 폭주, 예약 폭주. 예약만 돌린 결과로 결론을 내지 않는다.
- **사실과 가정을 구분한다**: 운영에서 확인한 값은 `[사실]`, 추정은 `[가정]`. 운영 기록을 받으면 가정을 교체한다(§12).
- 현재 phase에 속하지 않는 기술을 미리 넣지 않는다(phase 1에 Redis, phase 2에 Kafka). 다음 phase로 넘어가려면 그 phase 상세 계획의 완료 기준을 채우고 `phaseN/notes/reports/`에 보고서를, `phaseN/notes/design-guide.md`에 구조 설계서를 남긴다.

## 코드 규칙

- Rust: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` 통과(테스트 코드 포함). 요청 처리 경로에서 `unwrap`/`expect` 금지, 오류는 타입으로 구분한다.
- `domain` 크레이트는 입출력에 의존하지 않는다(순수 규칙과 타입).
- SQL은 sqlx로 직접 작성한다. ORM을 쓰지 않는다. 스키마 변경은 마이그레이션 파일로만 한다.
- 비동기 실행기 위에서 막히는 호출을 하지 않는다. 비밀번호 해시는 별도 스레드 풀에서 실행한다.
- 새 기능은 테스트를 먼저 쓴다. 판정 로직은 동시 실행 테스트가 필수다.
- 주석과 문서는 한국어, 코드 식별자는 영어.

## 성능 주장에 대한 규칙 (§9)

- "빨라졌다"는 숫자로만 말한다. 같은 k6 시나리오, 같은 규모로 전후를 비교하고 실행 조건(규모, 설정, 커밋)을 함께 기록한다.
- 부하 테스트 뒤에는 항상 정합성 검증 도구를 실행한다. 정합성이 깨진 실행의 성능 숫자는 무효다.
- 예약 응답 시간과 함께 **오픈부터 최종 결과까지 걸린 시간**, **평소 트래픽의 지연과 오류율**을 반드시 보고한다.
- 보고서에는 실행 환경을 적는다: Docker에 할당된 CPU·메모리, 부하 발생기와 시스템이 같은 장비인지. 노트북의 Docker 수치는 구성 간 비교용이지 운영 성능 추정치가 아니다.
- 각 단계 보고서에는 "운영 시스템 권고" 절을 둔다(§10).

## 명령

저장소 최상위에서 실행한다(기본 대상은 phase1, 다른 phase는 `PHASE=phase2`). phase 폴더 안에서 실행해도 같다. 전체 목록은 `make help`, 접속 주소는 `make ports`.

| 명령 | 하는 일 |
|---|---|
| `make up` / `make down` | MySQL과 관측 도구(Prometheus, Grafana) 기동 / 중지 |
| `make reset` | 컨테이너를 내리고 이 phase의 DB 데이터(`data/mysql`) 삭제 (빌드 캐시는 유지) |
| `make migrate` | DB 스키마 적용 |
| `make seed` | 가상 데이터 생성. 다시 만들려면 `SEED_ARGS=--reset`, 설정은 `SCENARIO=scenarios/<파일>.toml` |
| `make api` / `make api-stop` / `make api-logs` | 현재 phase의 예약 API 기동 / 중지 / 로그 |
| `make test` | 공용과 현재 phase의 테스트 전체 |
| `make lint` / `make fmt` | 형식 검사와 clippy / 형식 맞추기 |
| `make sqlx-prepare` | sqlx 오프라인 데이터 갱신 (쿼리를 바꾼 뒤) |
| `make loadtest` | 부하 테스트만. 예약 API가 떠 있어야 한다. 예: `make loadtest SCENARIO_JS=rush.js USERS=200`. 초기화하지 않은 DB에서 다시 돌리면 검증이 이전 실행의 예약을 위반으로 본다 |
| `make loadtest-selftest` | 부하 발생기의 자체 검사(난수, 인기 쏠림, 도착 모델). API가 없어도 된다 |
| `make verify` | 정합성 검증. 응답 기록과 대조하려면 `VERIFY_ARGS="--events <파일>"`. 도구의 종료 코드는 위반 2, 오류 1이지만 make를 거치면 둘 다 2가 된다 |
| `make report` | 마지막 부하 테스트와 검증 결과로 `<phase>/notes/reports/<이름>.md` 작성 |
| `make measure` | 측정 한 번: 가상 데이터를 **지우고 다시 만든 뒤** API → 부하 → 검증 → 서버 지표 → 보고서. 예: `make measure NAME=l1-1500-1`. 설정은 `USERS`, `SEED`, `BROWSE=off`, `RESERVE=off`, `DATA=volume` 등. 무효이거나 정합성이 깨지면 0이 아닌 코드로 끝난다 |
| `make summary` | 여러 측정의 중앙값·최소·최대 표. 예: `make summary NAMES="l1-1500-1 l1-1500-2 l1-1500-3" OUT=l1-1500-base` |
| `make smoke` | 한 번에: 스키마 → 가상 데이터 → API → 부하 테스트 → 검증 → 보고서 |
| `make e2e` | 예약 전체 흐름 확인: 열린 회차로 가상 데이터 → API → 로그인·예약·취소 → 정합성 검증 |
| `make web` / `make web-stop` | 화면(Next.js) 기동 / 중지 — `localhost:3000` |
| `make web-test` / `make web-lint` / `make web-install` | 화면 단위 테스트 / 형식·타입 검사 / 의존성 설치 |
| `make shell` / `make db` | 백엔드 워크스페이스 셸 / MySQL 클라이언트 |
| `make ports` | 이 phase의 접속 주소 |

- 호스트 포트는 phase 번호에 따라 100씩 띄운다: phase1은 화면 3000·API 8080·Grafana 3001·Prometheus 9090·MySQL 3306, phase2는 각각 +100. 그래서 두 phase를 나란히 띄울 수 있다.
- 특정 테스트만 돌릴 때: `make shell`로 들어가 `cargo test -p <크레이트> --test <이름>`.
- 화면에서 직접 써 보려면: `make seed SEED_ARGS=--reset SCENARIO=scenarios/phase1_dev.toml`(회차가 열려 있는 작은 단지. 기존 DB 데이터를 지운다) → `make api` → `make web`. 가상 계정은 `c1_u2`(관리자는 `c1_u1`), 비밀번호 `test-password`.
- `make db`는 `utf8mb4`로 접속한다. MySQL 명령줄 도구를 직접 쓸 때는 `--default-character-set=utf8mb4`를 붙인다(붙이지 않으면 `latin1`로 접속해 한글이 `??`로 보인다. 저장된 값은 정상이다).
- 접속 주소: 화면 `localhost:3000`, 예약 API `localhost:8080`, Prometheus `localhost:9090`, Grafana `localhost:3001`(대시보드 "Reservation Overview"). 포트가 겹치면 `.env.example`을 `.env`로 복사해 바꾼다.
- `make -n`(미리 보기)을 `measure`, `smoke`, `e2e`에 쓰지 않는다. 하위 make를 부르는 줄은 미리 보기에서도 실제로 실행되어 DB가 초기화된다.
- Claude Code의 샌드박스 안에서는 git 쓰기와 Docker 접속이 막힌다. `git commit`과 `make`(docker) 명령은 샌드박스 밖에서 실행해야 한다.

## 범위 밖 (요청 없이 구현하지 않는다)

단지서버 연동, 결제·좌석 임시 점유, 추첨, 대기 신청·자동 승계, 실제 입주민 인증, 알림, Redis Cluster, 방식 A를 기본 경로로 쓰는 것, 운영 서비스의 다른 기능과 배치 작업의 분석, 운영 장애의 재현. Redis는 phase 2 전에, Kafka는 phase 3 전에 넣지 않는다. (§2, §13)
