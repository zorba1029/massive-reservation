-- 초기 스키마. 모든 phase가 공용으로 쓴다. 이후 변경은 추가만 한다.
-- 모든 시각은 UTC다. 모든 테이블에 complex_id를 둔다(단지 격리).
-- 문자 집합과 정렬은 테이블마다 명시한다(utf8mb4, utf8mb4_0900_ai_ci). 서버의 기본값에 기대지 않기 위함이다.
-- utf8mb4_0900_ai_ci는 MySQL 8의 기본 정렬이며 한글을 올바르게 저장·검색·정렬한다.

CREATE TABLE complexes (
    id         BIGINT UNSIGNED NOT NULL AUTO_INCREMENT,
    name       VARCHAR(100)    NOT NULL,
    created_at DATETIME(6)     NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
    PRIMARY KEY (id)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_0900_ai_ci;

CREATE TABLE users (
    id            BIGINT UNSIGNED NOT NULL AUTO_INCREMENT,
    complex_id    BIGINT UNSIGNED NOT NULL,
    login         VARCHAR(64)     NOT NULL,
    password_hash VARCHAR(255)    NOT NULL,
    dong          VARCHAR(10)     NOT NULL,
    ho            VARCHAR(10)     NOT NULL,
    name          VARCHAR(50)     NOT NULL,
    created_at    DATETIME(6)     NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
    PRIMARY KEY (id),
    UNIQUE KEY uq_users_login (login),
    KEY ix_users_complex (complex_id),
    CONSTRAINT fk_users_complex FOREIGN KEY (complex_id) REFERENCES complexes (id)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_0900_ai_ci;

CREATE TABLE courses (
    id         BIGINT UNSIGNED NOT NULL AUTO_INCREMENT,
    complex_id BIGINT UNSIGNED NOT NULL,
    name       VARCHAR(100)    NOT NULL,
    PRIMARY KEY (id),
    KEY ix_courses_complex (complex_id)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_0900_ai_ci;

CREATE TABLE instructors (
    id         BIGINT UNSIGNED NOT NULL AUTO_INCREMENT,
    complex_id BIGINT UNSIGNED NOT NULL,
    name       VARCHAR(50)     NOT NULL,
    PRIMARY KEY (id),
    KEY ix_instructors_complex (complex_id)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_0900_ai_ci;

-- 회차: 한 단지의 한 달 치 예약 행사.
CREATE TABLE rounds (
    id           BIGINT UNSIGNED NOT NULL AUTO_INCREMENT,
    complex_id   BIGINT UNSIGNED NOT NULL,
    target_month CHAR(7)         NOT NULL, -- 예: '2026-12'
    open_at      DATETIME(6)     NOT NULL,
    close_at     DATETIME(6)     NOT NULL,
    max_per_user INT UNSIGNED    NOT NULL,
    PRIMARY KEY (id),
    UNIQUE KEY uq_rounds_complex_month (complex_id, target_month),
    CONSTRAINT fk_rounds_complex FOREIGN KEY (complex_id) REFERENCES complexes (id)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_0900_ai_ci;

-- 반: 예약 단위. 수업 시각은 요일 비트와 10분 칸 번호로 표현한다.
CREATE TABLE classes (
    id            BIGINT UNSIGNED  NOT NULL AUTO_INCREMENT,
    complex_id    BIGINT UNSIGNED  NOT NULL,
    round_id      BIGINT UNSIGNED  NOT NULL,
    course_id     BIGINT UNSIGNED  NOT NULL,
    instructor_id BIGINT UNSIGNED  NOT NULL,
    days_mask     TINYINT UNSIGNED NOT NULL, -- bit0 = 월 ... bit6 = 일
    start_block   TINYINT UNSIGNED NOT NULL, -- 0..143, 10분 칸
    block_count   TINYINT UNSIGNED NOT NULL,
    capacity      INT UNSIGNED     NOT NULL,
    reserved      INT UNSIGNED     NOT NULL DEFAULT 0,
    PRIMARY KEY (id),
    KEY ix_classes_round (round_id),
    CONSTRAINT fk_classes_round FOREIGN KEY (round_id) REFERENCES rounds (id),
    CONSTRAINT fk_classes_course FOREIGN KEY (course_id) REFERENCES courses (id),
    CONSTRAINT fk_classes_instructor FOREIGN KEY (instructor_id) REFERENCES instructors (id),
    CONSTRAINT ck_classes_capacity_positive CHECK (capacity > 0),
    -- 최종 방어선: 정원 초과 금지
    CONSTRAINT ck_classes_reserved_within_capacity CHECK (reserved <= capacity)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_0900_ai_ci;

-- 반이 차지하는 시간 칸. slot_id = day * 144 + block (0..1007)
CREATE TABLE class_slots (
    class_id   BIGINT UNSIGNED   NOT NULL,
    slot_id    SMALLINT UNSIGNED NOT NULL,
    complex_id BIGINT UNSIGNED   NOT NULL,
    PRIMARY KEY (class_id, slot_id),
    CONSTRAINT fk_class_slots_class FOREIGN KEY (class_id) REFERENCES classes (id)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_0900_ai_ci;

-- 예약: (반, 사용자)당 한 행. 취소 후 재예약은 같은 행을 갱신한다.
-- 판정·기록 경로의 잠금 범위를 좁게 유지하려고 아래 네 테이블에는 외래 키를 걸지 않는다.
CREATE TABLE reservations (
    id            BIGINT UNSIGNED NOT NULL AUTO_INCREMENT,
    complex_id    BIGINT UNSIGNED NOT NULL,
    round_id      BIGINT UNSIGNED NOT NULL,
    class_id      BIGINT UNSIGNED NOT NULL,
    user_id       BIGINT UNSIGNED NOT NULL,
    status        ENUM ('CONFIRMED', 'CANCELLED', 'REVOKED') NOT NULL,
    last_event_id BINARY(16)      NOT NULL,
    created_at    DATETIME(6)     NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
    updated_at    DATETIME(6)     NOT NULL DEFAULT CURRENT_TIMESTAMP(6) ON UPDATE CURRENT_TIMESTAMP(6),
    PRIMARY KEY (id),
    -- 최종 방어선: 중복 예약 금지
    UNIQUE KEY uq_reservations_class_user (class_id, user_id),
    KEY ix_reservations_round_user (round_id, user_id)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_0900_ai_ci;

-- 확정·취소·번복 이벤트의 추가 전용 기록. 이벤트의 순서는 id 순서다.
CREATE TABLE reservation_events (
    id         BIGINT UNSIGNED NOT NULL AUTO_INCREMENT,
    complex_id BIGINT UNSIGNED NOT NULL,
    round_id   BIGINT UNSIGNED NOT NULL,
    class_id   BIGINT UNSIGNED NOT NULL,
    user_id    BIGINT UNSIGNED NOT NULL,
    event_id   BINARY(16)      NOT NULL,
    kind       ENUM ('CONFIRMED', 'CANCELLED', 'REVOKED') NOT NULL,
    -- 멱등 키는 대소문자까지 정확히 일치해야 하므로 이 컬럼만 대소문자를 구분하는 정렬을 쓴다.
    idem_key   VARCHAR(64) CHARACTER SET ascii COLLATE ascii_bin NULL,
    created_at DATETIME(6)     NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
    PRIMARY KEY (id),
    -- 최종 방어선: 이벤트 중복 반영 금지
    UNIQUE KEY uq_events_event_id (event_id),
    -- 최종 방어선: 멱등. idem_key가 NULL인 행은 서로 충돌하지 않는다.
    UNIQUE KEY uq_events_idem (complex_id, user_id, idem_key),
    KEY ix_events_round (round_id),
    KEY ix_events_class_user (class_id, user_id)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_0900_ai_ci;

-- 사용자별 회차 예약 수. max_count는 rounds.max_per_user의 사본이다
-- (CHECK 제약은 다른 테이블을 참조할 수 없다).
CREATE TABLE user_round_quota (
    round_id       BIGINT UNSIGNED NOT NULL,
    user_id        BIGINT UNSIGNED NOT NULL,
    complex_id     BIGINT UNSIGNED NOT NULL,
    reserved_count INT UNSIGNED    NOT NULL DEFAULT 0,
    max_count      INT UNSIGNED    NOT NULL,
    PRIMARY KEY (round_id, user_id),
    -- 최종 방어선: 1인당 상한
    CONSTRAINT ck_quota_within_max CHECK (reserved_count <= max_count)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_0900_ai_ci;

-- 사용자가 차지한 시간 칸.
CREATE TABLE user_slots (
    round_id   BIGINT UNSIGNED   NOT NULL,
    user_id    BIGINT UNSIGNED   NOT NULL,
    slot_id    SMALLINT UNSIGNED NOT NULL,
    complex_id BIGINT UNSIGNED   NOT NULL,
    class_id   BIGINT UNSIGNED   NOT NULL,
    -- 최종 방어선: 시간 겹침 금지
    PRIMARY KEY (round_id, user_id, slot_id)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_0900_ai_ci;
