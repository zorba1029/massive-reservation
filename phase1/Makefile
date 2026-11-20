# 이 phase의 Makefile. 모든 대상은 Docker 컨테이너 안에서 실행한다.
# 호스트에는 Docker, make, git만 필요하다. 대상 목록: make help
#
# phase는 독립된 프로젝트다. 이 폴더 이름이 곧 phase 이름이다.
#   - Docker 프로젝트 이름: massive-reservation-<phase>
#   - DB 데이터: 이 폴더의 data/mysql
#   - 호스트 포트: phase1은 기본 포트, phase2는 +100, phase3은 +200
# 다음 phase를 시작할 때는 이 폴더를 통째로 복사한다(data, out 제외). 폴더 이름만 바꾸면 이름과 포트가 따라온다.
-include .env

PHASE := $(notdir $(CURDIR))
PHASE_NUM := $(patsubst phase%,%,$(PHASE))
ifeq ($(filter $(PHASE_NUM),1 2 3 4 5 6 7 8 9),)
$(error 폴더 이름이 phase1, phase2처럼 phase<번호>여야 한다: '$(PHASE)')
endif

# phase 번호에 따라 호스트 포트를 100씩 띄운다. .env나 명령줄에서 각 포트를 따로 정할 수도 있다.
PORT_OFFSET := $(shell echo $$((($(PHASE_NUM) - 1) * 100)))
MYSQL_HOST_PORT ?= $(shell echo $$((3306 + $(PORT_OFFSET))))
API_HOST_PORT ?= $(shell echo $$((8080 + $(PORT_OFFSET))))
WEB_HOST_PORT ?= $(shell echo $$((3000 + $(PORT_OFFSET))))
PROMETHEUS_HOST_PORT ?= $(shell echo $$((9090 + $(PORT_OFFSET))))
GRAFANA_HOST_PORT ?= $(shell echo $$((3001 + $(PORT_OFFSET))))

# 가상 데이터 설정(이 폴더 기준 경로)과 부하 시나리오(shared/loadtest/scenarios의 파일 이름).
SCENARIO ?= scenarios/phase1_base.toml
SCENARIO_JS ?= smoke.js
REPORT_NAME ?= smoke

export

# Rust 빌드 캐시 볼륨은 모든 phase가 함께 쓴다. 없으면 만든다(이미 있으면 아무 일도 하지 않는다).
CACHE_VOLUMES := $(shell docker volume create massive-reservation_cargo-registry >/dev/null 2>&1; \
	docker volume create massive-reservation_cargo-target >/dev/null 2>&1; echo ok)

# DATA=volume이면 MySQL 데이터를 Docker 볼륨에 둔다(비교 실험용, docker-compose.volume.yml).
# 기본은 이 폴더의 data/mysql이다. 값을 바꾸면 MySQL 컨테이너가 다시 만들어진다.
ifeq ($(DATA),volume)
DC = docker compose -f docker-compose.yml -f docker-compose.volume.yml
MYSQL_DATA_KIND ?= Docker 볼륨
else
DC = docker compose
endif
# 터미널이 아닐 때는 TTY를 할당하지 않는다.
TTY := $(shell [ -t 0 ] || echo -T)
# 이 phase의 Cargo 워크스페이스에서 명령을 실행한다.
DEV = $(DC) run --rm $(TTY) dev
# 컨테이너 안에서 본 이 phase의 폴더.
IN_CONTAINER = /workspace/$(PHASE)

.PHONY: help ports up down reset migrate db seed api api-logs api-stop \
	test lint fmt shell sqlx-prepare loadtest loadtest-selftest verify report smoke e2e measure summary \
	web web-stop web-install web-test web-lint

help: ## 대상 목록
	@echo "$(PHASE)의 대상 (접속 주소는 make ports)"
	@grep -E '^[a-z0-9-]+:.*## ' $(firstword $(MAKEFILE_LIST)) | awk -F ':.*## ' '{printf "  %-14s %s\n", $$1, $$2}'

ports: ## 이 phase의 접속 주소
	@echo "$(PHASE) (Docker 프로젝트 massive-reservation-$(PHASE), DB 데이터 $(PHASE)/data/mysql)"
	@echo "  화면        http://localhost:$(WEB_HOST_PORT)"
	@echo "  예약 API    http://localhost:$(API_HOST_PORT)"
	@echo "  Grafana     http://localhost:$(GRAFANA_HOST_PORT)"
	@echo "  Prometheus  http://localhost:$(PROMETHEUS_HOST_PORT)"
	@echo "  MySQL       localhost:$(MYSQL_HOST_PORT)"

# ---- 환경 ----

up: ## MySQL과 관측 도구 기동 (MySQL이 준비될 때까지 최대 120초 대기)
	mkdir -p data/mysql out
	$(DC) up -d --wait --wait-timeout 120 mysql
	$(DC) up -d mysqld-exporter prometheus grafana

down: ## 컨테이너 중지 (DB 데이터는 유지)
	$(DC) --profile tools down

reset: ## 컨테이너를 내리고 이 phase의 DB 데이터 삭제 (빌드 캐시는 유지)
	$(DC) --profile tools down
	rm -rf data/mysql

migrate: up ## DB 스키마 적용 (backend/migrations)
	$(DEV) sqlx migrate run --source ../migrations

db: ## MySQL 클라이언트 접속 (한글이 보이도록 utf8mb4로 접속한다)
	$(DC) exec mysql mysql -uroot -proot --default-character-set=utf8mb4 reservation

seed: migrate ## 가상 데이터 생성 (다시 만들려면 SEED_ARGS=--reset)
	$(DEV) cargo run --release -q -p seeder -- --config $(IN_CONTAINER)/$(SCENARIO) $(SEED_ARGS)

api: up ## 예약 API 기동 (준비될 때까지 대기)
	$(DC) up -d --wait --wait-timeout 600 api

api-logs: ## 예약 API 로그
	$(DC) logs --tail 100 api

api-stop: ## 예약 API 중지
	$(DC) rm -sf api

# ---- 개발 ----

test: migrate ## 백엔드 테스트 전체
	$(DEV) cargo test --workspace

lint: migrate ## 형식 검사와 clippy
	$(DEV) sh -c "cargo fmt --check && cargo clippy --all-targets -- -D warnings"

fmt: ## 코드 형식 맞추기
	$(DEV) cargo fmt

shell: ## 백엔드 워크스페이스의 셸
	$(DC) run --rm dev bash

sqlx-prepare: migrate ## sqlx 오프라인 데이터 갱신 (쿼리를 바꾼 뒤 실행하고 .sqlx를 커밋)
	$(DEV) cargo sqlx prepare --workspace -- --all-targets

# ---- 측정 ----

# 부하 시나리오에 넘기는 설정. 값이 없으면 시나리오의 기본값을 쓴다.
LOADTEST_ENV := USERS COMPLEXES USERS_PER_COMPLEX SEED OPEN_IN_SEC BG_RPS BROWSE_INTERVAL_SEC \
	WISHES ZIPF DOUBLE_CLICK_RATIO SLOW_MS SLOW_RETRY_RATIO CANCEL_AFTER_SEC CANCEL_RATIO REGRAB_SEC \
	REQUEST_TIMEOUT_MS QUICK_TIMEOUT_MS STEADY_PREALLOC_MS LOGIN_WINDOW_SEC RUSH_COMPLEXES BROWSE RESERVE BACKGROUND
# 오픈 폭주 시나리오는 사용자가 받은 응답을 한 줄씩 out/events.jsonl에 남긴다(검증 도구가 읽는다).
K6_ARGS := $(if $(filter rush.js,$(SCENARIO_JS)),--log-format raw --console-output /loadtest/out/events.jsonl)

loadtest: ## 부하 테스트 (예: make loadtest SCENARIO_JS=rush.js USERS=200). 예약 API가 떠 있어야 한다
	mkdir -p out
	@# k6는 기록 파일에 이어 쓴다. 이전 실행의 기록이 섞이지 않게 먼저 지운다.
	$(if $(K6_ARGS),rm -f out/events.jsonl)
	$(DC) run --rm $(TTY) $(foreach v,$(LOADTEST_ENV),-e $(v)) \
		k6 run $(K6_ARGS) /loadtest/scenarios/$(SCENARIO_JS)

loadtest-selftest: ## 부하 발생기의 자체 검사 (난수, 인기 쏠림, 도착 모델. API가 없어도 된다)
	$(DC) run --rm $(TTY) --no-deps k6 run /loadtest/scenarios/selftest.js

verify: up ## 정합성 검증 (위반이 있으면 종료 코드 2)
	$(DEV) cargo run --release -q -p verifier -- $(VERIFY_ARGS)

report: ## 마지막 부하 테스트와 검증 결과로 보고서 작성 (notes/reports/<이름>.md)
	GIT_COMMIT="$$(git rev-parse --short HEAD)" \
	K6_VERSION="$$($(DC) run --rm -T k6 version 2>/dev/null | head -1)" \
	$(DC) run --rm $(TTY) -e GIT_COMMIT -e K6_VERSION -e PHASE -e SCENARIO -e USERS -e BG_RPS -e LOADGEN_PLACEMENT \
		-w /workspace dev shared/scripts/report.sh $(PHASE) $(REPORT_NAME)

smoke: ## 한 번에: 스키마 → 가상 데이터 → API → 부하 테스트 → 검증 → 보고서
	@rm -f out/summary.json out/verify.json; \
	trap '$(MAKE) --no-print-directory api-stop' EXIT; \
	$(MAKE) --no-print-directory seed SEED_ARGS=--reset || exit 1; \
	$(MAKE) --no-print-directory api || exit 1; \
	status=0; \
	$(MAKE) --no-print-directory loadtest || status=1; \
	$(MAKE) --no-print-directory verify VERIFY_ARGS="--out $(IN_CONTAINER)/out/verify.json" || status=1; \
	$(MAKE) --no-print-directory report REPORT_NAME=smoke || status=1; \
	exit $$status

# 측정 한 번. 이전 산출물을 지우고, 가상 데이터를 다시 만들고, API를 다시 띄운 뒤 부하 → 검증 → 서버 지표 → 보고서.
# 어느 단계가 실패해도 보고서는 쓰고 0이 아닌 코드로 끝난다.
# make는 실패한 명령의 종료 코드를 구별해 주지 않으므로, 검증 결과는 종료 코드가 아니라 verify.json으로 판단한다.
MEASURE_ENV := GIT_COMMIT K6_VERSION PHASE SCENARIO CONFIG_LABEL LOADGEN_PLACEMENT MYSQL_DATA_KIND
CONFIG_LABEL ?= L1
MYSQL_DATA_KIND ?= 프로젝트 폴더(바인드 마운트)
# 예약 흐름을 끄면 응답 기록이 없으므로 기록 대조 없이 DB만 검사한다.
VERIFY_EVENTS := $(if $(filter off,$(RESERVE)),,--events $(IN_CONTAINER)/out/events.jsonl)

measure: ## 측정 한 번 (가상 데이터를 지우고 다시 만든다). 예: make measure NAME=l1-1500-1 USERS=1500
	@test -n "$(NAME)" || { echo "NAME=<측정 이름>이 필요하다 (예: make measure NAME=l1-1500-1)"; exit 1; }
	@rm -f out/summary.json out/events.jsonl out/verify.json out/server.json out/loadgen-stats.txt; \
	trap '$(MAKE) --no-print-directory api-stop' EXIT; \
	status=0; \
	$(MAKE) --no-print-directory api-stop; \
	$(MAKE) --no-print-directory seed SEED_ARGS=--reset || status=1; \
	[ $$status -ne 0 ] || $(MAKE) --no-print-directory api || status=1; \
	start=$$(date +%s); \
	( while :; do ids=$$(docker ps -q --filter label=com.docker.compose.project=massive-reservation-$(PHASE) \
			--filter label=com.docker.compose.service=k6); \
		[ -z "$$ids" ] || docker stats --no-stream --format '{{.MemUsage}}' $$ids >> out/loadgen-stats.txt 2>/dev/null; \
		sleep 2; done ) & stats_pid=$$!; \
	[ $$status -ne 0 ] || $(MAKE) --no-print-directory loadtest SCENARIO_JS=rush.js || status=1; \
	kill $$stats_pid 2>/dev/null || true; \
	sleep 3; end=$$(date +%s); \
	[ ! -s out/summary.json ] || $(MAKE) --no-print-directory verify \
		VERIFY_ARGS="$(VERIFY_EVENTS) --out $(IN_CONTAINER)/out/verify.json" || status=1; \
	$(DC) run --rm $(TTY) -w /workspace dev shared/scripts/server-metrics.sh $$start $$end $(IN_CONTAINER)/out/server.json || true; \
	GIT_COMMIT="$$(git rev-parse --short HEAD)$$(git diff --quiet HEAD || echo ' (커밋하지 않은 변경 있음)')" \
	K6_VERSION="$$($(DC) run --rm -T --no-deps k6 version 2>/dev/null | head -1)" \
	$(DC) run --rm $(TTY) $(foreach v,$(MEASURE_ENV),-e $(v)) \
		-w /workspace dev shared/scripts/measure-report.sh $(PHASE) $(NAME) || status=1; \
	mkdir -p out/runs/$(NAME); \
	for f in summary.json events.jsonl verify.json server.json loadgen-stats.txt; do [ ! -s out/$$f ] || cp out/$$f out/runs/$(NAME)/$$f; done; \
	exit $$status

summary: ## 여러 측정의 중앙값 표. 예: make summary NAMES="l1-1500-1 l1-1500-2 l1-1500-3" OUT=l1-1500
	@test -n "$(NAMES)" -a -n "$(OUT)" || { echo 'NAMES="<측정 이름>..."과 OUT=<출력 이름>이 필요하다'; exit 1; }
	$(DC) run --rm $(TTY) -w /workspace dev shared/scripts/summary.sh $(PHASE) $(OUT) $(NAMES)

e2e: ## 예약 전체 흐름 확인: 가상 데이터(열린 회차) → API → 로그인·예약·취소 → 정합성 검증
	@trap '$(MAKE) --no-print-directory api-stop' EXIT; \
	$(MAKE) --no-print-directory seed SEED_ARGS=--reset SCENARIO=scenarios/phase1_dev.toml || exit 1; \
	$(MAKE) --no-print-directory api || exit 1; \
	$(DC) run --rm $(TTY) -w $(IN_CONTAINER) dev scripts/e2e-reserve.sh || exit 1; \
	$(MAKE) --no-print-directory verify

# ---- 화면 ----

WEB = $(DC) run --rm $(TTY) --no-deps web

web: ## 화면(Next.js) 기동
	$(DC) up -d web
	@echo "화면: http://localhost:$(WEB_HOST_PORT)"

web-stop: ## 화면 중지
	$(DC) rm -sf web

web-install: ## 화면 의존성 설치 (package-lock.json 기준). 처음 한 번, 그리고 패키지를 바꾼 뒤
	$(WEB) npm ci

web-test: ## 화면 단위 테스트
	$(WEB) npm test

web-lint: ## 화면 형식 검사와 타입 검사
	$(WEB) sh -c "npm run lint && npm run typecheck"
