# 모든 대상은 Docker 컨테이너 안에서 실행한다. 호스트에는 Docker, make, git만 필요하다.
# 사용 가능한 대상 목록: make help
#
# step마다 독립된 환경이다. 대상 step은 STEP으로 고른다(기본 step1). 예: make api STEP=step2
#   - Docker 프로젝트 이름: massive-reservation-<step>
#   - DB 데이터: data/<step>/mysql
#   - 호스트 포트: step1은 기본 포트, step2는 +100, step3은 +200
-include .env

STEP ?= step1
ifeq ($(filter $(STEP),step1 step2 step3),)
$(error STEP은 step1, step2, step3 중 하나여야 한다: '$(STEP)')
endif

# step 번호에 따라 호스트 포트를 100씩 띄운다. .env나 명령줄에서 각 포트를 따로 정할 수도 있다.
STEP_NUM := $(patsubst step%,%,$(STEP))
PORT_OFFSET := $(shell echo $$((($(STEP_NUM) - 1) * 100)))
MYSQL_HOST_PORT ?= $(shell echo $$((3306 + $(PORT_OFFSET))))
API_HOST_PORT ?= $(shell echo $$((8080 + $(PORT_OFFSET))))
WEB_HOST_PORT ?= $(shell echo $$((3000 + $(PORT_OFFSET))))
PROMETHEUS_HOST_PORT ?= $(shell echo $$((9090 + $(PORT_OFFSET))))
GRAFANA_HOST_PORT ?= $(shell echo $$((3001 + $(PORT_OFFSET))))

# 가상 데이터 설정과 부하 시나리오.
SCENARIO ?= scenarios/step1_base.toml
SCENARIO_JS ?= smoke.js
REPORT_NAME ?= smoke

export

DC = docker compose -f infra/docker-compose.yml
# 터미널이 아닐 때는 TTY를 할당하지 않는다.
TTY := $(shell [ -t 0 ] || echo -T)
# 공용(순수 규칙)과 현재 step의 Cargo 워크스페이스.
DEV_COMMON = $(DC) run --rm $(TTY) -w /workspace/backend/common/rust dev
DEV_STEP = $(DC) run --rm $(TTY) -w /workspace/backend/$(STEP)/rust-axum dev
# DB 데이터 위치.
DATA_DIR = data/$(STEP)/mysql

.PHONY: help ports up down reset migrate db seed api api-logs api-stop \
	test lint fmt shell shell-common sqlx-prepare loadtest verify report smoke \
	web web-stop web-install web-test web-lint e2e

help: ## 대상 목록
	@grep -E '^[a-z0-9-]+:.*## ' $(MAKEFILE_LIST) | awk -F ':.*## ' '{printf "  %-14s %s\n", $$1, $$2}'

ports: ## 현재 step의 접속 주소
	@echo "$(STEP) (Docker 프로젝트 massive-reservation-$(STEP), DB 데이터 $(DATA_DIR))"
	@echo "  화면        http://localhost:$(WEB_HOST_PORT)"
	@echo "  예약 API    http://localhost:$(API_HOST_PORT)"
	@echo "  Grafana     http://localhost:$(GRAFANA_HOST_PORT)"
	@echo "  Prometheus  http://localhost:$(PROMETHEUS_HOST_PORT)"
	@echo "  MySQL       localhost:$(MYSQL_HOST_PORT)"

# ---- 환경 ----

up: ## MySQL과 관측 도구 기동 (MySQL이 준비될 때까지 최대 120초 대기)
	mkdir -p $(DATA_DIR)
	$(DC) up -d --wait --wait-timeout 120 mysql
	$(DC) up -d mysqld-exporter prometheus grafana

down: ## 컨테이너 중지 (DB 데이터는 유지)
	$(DC) --profile tools down

reset: ## 컨테이너를 내리고 이 step의 DB 데이터 삭제 (빌드 캐시는 유지)
	$(DC) --profile tools down
	rm -rf $(DATA_DIR)

migrate: up ## DB 스키마 적용 (이 step의 backend/<step>/migrations)
	$(DEV_STEP) sqlx migrate run --source ../migrations

db: ## MySQL 클라이언트 접속
	$(DC) exec mysql mysql -uroot -proot reservation

seed: migrate ## 가상 데이터 생성 (다시 만들려면 SEED_ARGS=--reset)
	$(DEV_STEP) cargo run --release -q -p seeder -- --config /workspace/$(SCENARIO) $(SEED_ARGS)

api: up ## 현재 step의 예약 API 기동 (준비될 때까지 대기)
	$(DC) up -d --wait --wait-timeout 600 api

api-logs: ## 예약 API 로그
	$(DC) logs --tail 100 api

api-stop: ## 예약 API 중지
	$(DC) rm -sf api

# ---- 개발 ----

test: migrate ## 공용과 현재 step의 테스트
	$(DEV_COMMON) cargo test --workspace
	$(DEV_STEP) cargo test --workspace

lint: migrate ## 형식 검사와 clippy
	$(DEV_COMMON) sh -c "cargo fmt --check && cargo clippy --all-targets -- -D warnings"
	$(DEV_STEP) sh -c "cargo fmt --check && cargo clippy --all-targets -- -D warnings"

fmt: ## 코드 형식 맞추기
	$(DEV_COMMON) cargo fmt
	$(DEV_STEP) cargo fmt

shell-common: ## 공용 워크스페이스의 셸
	$(DC) run --rm -w /workspace/backend/common/rust dev bash

shell: ## 현재 step 워크스페이스의 셸
	$(DC) run --rm -w /workspace/backend/$(STEP)/rust-axum dev bash

sqlx-prepare: migrate ## sqlx 오프라인 데이터 갱신 (쿼리를 바꾼 뒤 실행하고 .sqlx를 커밋)
	$(DEV_STEP) cargo sqlx prepare --workspace -- --all-targets

# ---- 측정 ----

loadtest: ## 부하 테스트 (예: make loadtest USERS=200). 예약 API가 떠 있어야 한다
	mkdir -p loadtest/out
	$(DC) run --rm $(TTY) -e USERS -e COMPLEXES -e USERS_PER_COMPLEX -e OPEN_IN_SEC -e BG_RPS -e BROWSE_INTERVAL_SEC \
		k6 run /loadtest/scenarios/$(SCENARIO_JS)

verify: up ## 정합성 검증 (위반이 있으면 종료 코드 2)
	$(DEV_STEP) cargo run --release -q -p verifier -- $(VERIFY_ARGS)

report: ## 마지막 부하 테스트와 검증 결과로 보고서 작성
	GIT_COMMIT="$$(git rev-parse --short HEAD)" \
	K6_VERSION="$$($(DC) run --rm -T k6 version 2>/dev/null | head -1)" \
	$(DC) run --rm $(TTY) -e GIT_COMMIT -e K6_VERSION -e STEP -e SCENARIO -e USERS -e BG_RPS -e LOADGEN_PLACEMENT \
		-w /workspace dev scripts/report.sh $(STEP) $(REPORT_NAME)

smoke: ## 한 번에: 스키마 → 가상 데이터 → API → 부하 테스트 → 검증 → 보고서
	@rm -f loadtest/out/summary.json loadtest/out/verify.json; \
	trap '$(MAKE) --no-print-directory api-stop' EXIT; \
	$(MAKE) --no-print-directory seed SEED_ARGS=--reset || exit 1; \
	$(MAKE) --no-print-directory api || exit 1; \
	status=0; \
	$(MAKE) --no-print-directory loadtest || status=1; \
	$(MAKE) --no-print-directory verify VERIFY_ARGS="--out /workspace/loadtest/out/verify.json" || status=1; \
	$(MAKE) --no-print-directory report REPORT_NAME=smoke || status=1; \
	exit $$status

e2e: ## 예약 전체 흐름 확인: 가상 데이터(열린 회차) → API → 로그인·예약·취소 → 정합성 검증
	@trap '$(MAKE) --no-print-directory api-stop' EXIT; \
	$(MAKE) --no-print-directory seed SEED_ARGS=--reset SCENARIO=scenarios/step1_dev.toml || exit 1; \
	$(MAKE) --no-print-directory api || exit 1; \
	$(DC) run --rm $(TTY) -w /workspace dev scripts/e2e-reserve.sh || exit 1; \
	$(MAKE) --no-print-directory verify

# ---- 화면 ----

WEB = $(DC) run --rm $(TTY) --no-deps web

web: ## 화면(Next.js) 기동
	$(DC) up -d web
	@echo "화면: http://localhost:$(WEB_HOST_PORT)"

web-stop: ## 화면 중지
	$(DC) rm -sf web

web-install: ## 화면 의존성 설치 (package-lock.json 기준)
	$(WEB) npm ci

web-test: ## 화면 단위 테스트
	$(WEB) npm test

web-lint: ## 화면 형식 검사와 타입 검사
	$(WEB) sh -c "npm run lint && npm run typecheck"
