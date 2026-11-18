# 모든 대상은 Docker 컨테이너 안에서 실행한다. 호스트에는 Docker, make, git만 필요하다.
-include .env
export

STEP ?= step1
export STEP

DC = docker compose -f infra/docker-compose.yml
# 터미널이 아닐 때는 TTY를 할당하지 않는다.
TTY := $(shell [ -t 0 ] || echo -T)
DEV_COMMON = $(DC) run --rm $(TTY) -w /workspace/backend/common/rust dev
DEV_STEP = $(DC) run --rm $(TTY) -w /workspace/backend/$(STEP)/rust-axum dev

.PHONY: test lint fmt shell shell-common sqlx-prepare up down reset migrate db seed api api-logs api-stop verify loadtest

SCENARIO_JS ?= smoke.js

SCENARIO ?= scenarios/step1_base.toml

up: ## MySQL과 관측 도구 기동 (MySQL이 준비될 때까지 최대 60초 대기)
	$(DC) up -d --wait --wait-timeout 60 mysql
	$(DC) up -d mysqld-exporter prometheus grafana

down: ## 컨테이너 중지
	$(DC) --profile tools down

reset: ## 컨테이너와 데이터 볼륨 삭제 (빌드 캐시 볼륨은 유지)
	$(DC) --profile tools down
	-docker volume rm massive-reservation_mysql-data

migrate: up ## DB 스키마 적용
	$(DEV_COMMON) sqlx migrate run

db: ## MySQL 클라이언트 접속
	$(DC) exec mysql mysql -uroot -proot reservation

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

sqlx-prepare: migrate ## sqlx 오프라인 데이터 갱신 (DB가 떠 있어야 한다)
	$(DEV_COMMON) cargo sqlx prepare --workspace -- --all-targets
	$(DEV_STEP) cargo sqlx prepare --workspace -- --all-targets

seed: migrate ## 가상 데이터 생성 (다시 만들려면 SEED_ARGS=--reset)
	$(DEV_COMMON) cargo run --release -q -p seeder -- --config /workspace/$(SCENARIO) $(SEED_ARGS)

api: up ## 현재 step의 예약 API 기동 (준비될 때까지 대기)
	$(DC) up -d --wait --wait-timeout 600 api

api-logs: ## 예약 API 로그
	$(DC) logs --tail 100 api

api-stop: ## 예약 API 중지
	$(DC) rm -sf api

verify: up ## 정합성 검증 (위반이 있으면 종료 코드 2)
	$(DEV_COMMON) cargo run --release -q -p verifier -- $(VERIFY_ARGS)

loadtest: ## 부하 테스트 (예: make loadtest USERS=200). 예약 API가 떠 있어야 한다
	mkdir -p loadtest/out
	$(DC) run --rm $(TTY) -e USERS -e COMPLEXES -e OPEN_IN_SEC -e BG_RPS -e BROWSE_INTERVAL_SEC \
		k6 run /loadtest/scenarios/$(SCENARIO_JS)
