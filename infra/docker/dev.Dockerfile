# Rust 개발·실행용 이미지. 모든 cargo·sqlx·jq 명령은 이 이미지 안에서 실행한다.
FROM rust:1.100.0-bookworm

RUN apt-get update \
    && apt-get install -y --no-install-recommends jq curl default-mysql-client \
    && rm -rf /var/lib/apt/lists/*

RUN rustup component add rustfmt clippy

RUN cargo install sqlx-cli --no-default-features --features mysql,rustls --locked

ENV CARGO_TARGET_DIR=/cargo-target
WORKDIR /workspace/backend
