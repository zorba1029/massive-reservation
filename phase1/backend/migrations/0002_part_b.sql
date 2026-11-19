-- Part B 추가분. 기존 테이블의 의미는 바꾸지 않는다.

-- 관리자 표시.
ALTER TABLE users
    ADD COLUMN is_admin TINYINT(1) NOT NULL DEFAULT 0;

-- 평소 서비스를 대신하는 기능용 테이블(공지, 방문 기록).
CREATE TABLE notices (
    id         BIGINT UNSIGNED NOT NULL AUTO_INCREMENT,
    complex_id BIGINT UNSIGNED NOT NULL,
    title      VARCHAR(200)    NOT NULL,
    body       TEXT            NOT NULL,
    created_at DATETIME(6)     NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
    PRIMARY KEY (id),
    KEY ix_notices_complex (complex_id, id)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_0900_ai_ci;

CREATE TABLE visits (
    id         BIGINT UNSIGNED NOT NULL AUTO_INCREMENT,
    complex_id BIGINT UNSIGNED NOT NULL,
    user_id    BIGINT UNSIGNED NOT NULL,
    created_at DATETIME(6)     NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
    PRIMARY KEY (id),
    KEY ix_visits_complex (complex_id)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_0900_ai_ci;

-- 지금까지 애플리케이션에서만 검증하던 범위를 DB에서도 막는다.
ALTER TABLE classes
    ADD CONSTRAINT ck_classes_days CHECK (days_mask BETWEEN 1 AND 127),
    ADD CONSTRAINT ck_classes_blocks_positive CHECK (block_count > 0),
    ADD CONSTRAINT ck_classes_within_day CHECK (start_block + block_count <= 144);

ALTER TABLE rounds
    ADD CONSTRAINT ck_rounds_close_after_open CHECK (close_at > open_at),
    ADD CONSTRAINT ck_rounds_limit_positive CHECK (max_per_user > 0);
