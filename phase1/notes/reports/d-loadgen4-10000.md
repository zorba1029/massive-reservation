# 측정 보고서 — phase1 / d-loadgen4-10000

**결과: 무효 (부하 발생기가 밀림(전송 지연 p99 348ms)), 정합성 통과**

이 실행의 성능 수치는 **무효**다. 아래 표는 원인을 찾는 데만 쓴다.

## 실행 조건

| 항목 | 값 |
|---|---|
| 실행 시각 (UTC) | 2026-11-20 07:22:52 |
| git 커밋 | 03dcba3 (커밋하지 않은 변경 있음) |
| 구성 | L1 |
| 가상 데이터 설정 | scenarios/phase1_scale.toml |
| 부하 발생기 | k6 v2.4.0 (commit/dd9395906d, go1.27.3, linux/arm64) |
| 부하 발생기와 시스템 | 같은 장비에서 실행 |
| Docker에 할당된 자원 | CPU 14개, 메모리 23.5GB |
| DB 데이터 위치 | 프로젝트 폴더(바인드 마운트) |
| 이미지 | grafana/grafana:13.3.1 grafana/k6:2.4.0 massive-reservation-dev mysql:8.4 node:24-slim prom/mysqld-exporter:v0.21.0 prom/prometheus:v3.16.0 |

같은 장비의 Docker에서 잰 수치는 구성 간 비교용이며, 운영 성능의 추정치가 아니다.

### 부하 설정 (모두 [가정])

| 설정 | 값 |
|---|---|
| `users` | 10000 |
| `complexes` | 1 |
| `rush_complexes` | 1 |
| `users_per_complex` | 12000 |
| `seed` | 42 |
| `login_window_sec` | 20 |
| `open_in_sec` | 30 |
| `bg_rps` | 50 |
| `browse_interval_sec` | 5 |
| `wishes` | 3 |
| `zipf` | 1 |
| `double_click_ratio` | 0.08 |
| `slow_ms` | 3000 |
| `slow_retry_ratio` | 0.3 |
| `cancel_after_sec` | 30 |
| `cancel_ratio` | 0.05 |
| `regrab_sec` | 15 |
| `request_timeout_ms` | 10000 |
| `quick_timeout_ms` | 3000 |
| `steady_prealloc_ms` | 3000 |
| `browse` | true |
| `reserve` | true |
| `background` | true |
| 초당 조회 수 | 2000 |
| 실행 ID | rmwonh3zu |

## 사용자 관점

| 지표 | 값 |
|---|---|
| 확정을 얻은 사용자 비율(취소 전) | 7.5% |
| 오픈부터 최종 결과까지 p50 / p95 / p99 (ms) | 7852 / 9251.1 / 10642.01 |
| 첫 요청부터 최종 결과까지 p50 / p95 / p99 (ms) | 6671.94 / 7488.91 / 7864.12 |
| 결과를 모르는 (사용자, 반) 수 | 0 |

오픈부터 최종 결과까지의 시간에는 사용자의 도착 시각(오픈 후 최대 11초)이 들어 있다. 사용자가 기다린 시간은 첫 요청부터 잰 값이다.

### 버튼을 누른 뒤 결과까지 기다린 시간 (ms)

| 대상 | 최소 | 평균 | 중간값 | p95 | p99 | 최대 |
|---|---|---|---|---|---|---|
| 자리를 잡은 사용자 | 184.91 | 775.16 | 828.92 | 1041.81 | 1141.69 | 5041.4 |
| 희망 반이 모두 실패한 사용자 | 1.37 | 5626.39 | 6776.16 | 7505.89 | 7867.12 | 8311.76 |
| 전체 | 1.37 | 5262.55 | 6671.94 | 7488.91 | 7864.12 | 8311.76 |

첫 예약 요청을 보낸 순간부터 잰다. 희망 반을 차례로 시도한 시간이 모두 들어 있다. 부하 발생기와 서버가 같은 장비에 있어 통신 시간은 거의 없다.

### 예약 응답의 종류

| 응답 | 건수 | 비율 |
|---|---|---|
| `SOLD_OUT` | 32689 | 97.45% |
| `CONFIRMED` | 854 | 2.55% |

## 요청 관점

| 흐름 | 요청 수 | p50 / p95 / p99 (ms) | 실패율(5xx, 응답 없음) |
|---|---|---|---|
| background | 5000 | 0.75 / 787.33 / 1273.84 | 0% |
| browse | 220606 | 0.85 / 873.84 / 1301.76 | 0% |
| reserve | 33586 | 1199.07 / 2362.64 / 2564.74 | 0% |

## 평소 서비스 (불변 조건 5)

| 구간 | p99 (ms) | 실패율 |
|---|---|---|
| 로그인 구간 | 59.04 | 0% |
| 오픈 전(조용한 구간) | 3.09 | 0% |
| 폭주 구간(오픈 후 15초) | 1441.4 | 0% |
| 그 뒤 | 955.02 | 0% |

폭주 구간 p99 ÷ 오픈 전 p99: **466.85배**

## 서버

| 지표 | 값 |
|---|---|
| 연결 대기 p99의 최댓값, 풀 `default` (ms) | 1981.99 |
| 서버가 잰 응답 p99의 최댓값, `browse` (ms) | 1979.31 |
| 서버가 잰 응답 p99의 최댓값, `other` (ms) | 1950 |
| 서버가 잰 응답 p99의 최댓값, `reserve` (ms) | 2986.02 |
| 서버가 잰 응답 p99의 최댓값, `background` (ms) | 1980.22 |
| MySQL 연결 수 최댓값 | 53 |
| 실행 중인 MySQL 스레드 최댓값 | 31 |
| 행 잠금 대기 횟수 | 10193 |
| 행 잠금 대기 시간 합 (ms) | 105365 |
| MySQL 쿼리 수 | 1280148 |

p99의 최댓값은 5초 창으로 잰 p99 가운데 가장 큰 값이다. 서버의 응답 시간 구간이 3초까지만 나뉘어 있어 그보다 느린 응답은 3초로 보인다.

**서버가 잰 응답 시간은 폭주의 첫 순간을 놓친다.** 측정마다 API를 다시 띄우는데, Prometheus는 새로 생긴 지표의 첫 값을 증가분으로 세지 않는다. 응답 시간은 위의 사용자 쪽 수치를 기준으로 본다. 연결 대기 시간은 API가 뜰 때부터 지표가 있어 이 문제가 없다.

### 서버가 센 판정 결과

| 작업/결과 | 건수 |
|---|---|
| `cancel/BUSY` | 0 |
| `cancel/CANCELLED` | 43 |
| `cancel/CLOSED` | 0 |
| `cancel/FORBIDDEN` | 0 |
| `cancel/IDEMPOTENCY_KEY_REUSED` | 0 |
| `cancel/INTERNAL` | 0 |
| `cancel/NOT_FOUND` | 0 |
| `cancel/REPLAYED` | 0 |
| `cancel/UNKNOWN` | 0 |
| `reserve/BUSY` | 0 |
| `reserve/CLOSED` | 0 |
| `reserve/CONFIRMED` | 793 |
| `reserve/DUPLICATE` | 0 |
| `reserve/FORBIDDEN` | 0 |
| `reserve/IDEMPOTENCY_KEY_REUSED` | 0 |
| `reserve/INTERNAL` | 0 |
| `reserve/LIMIT_EXCEEDED` | 0 |
| `reserve/NOT_FOUND` | 0 |
| `reserve/NOT_OPEN` | 0 |
| `reserve/REPLAYED` | 61 |
| `reserve/SOLD_OUT` | 32689 |
| `reserve/TIME_CONFLICT` | 0 |
| `reserve/UNKNOWN` | 0 |

## 부하 발생기

| 지표 | 값 |
|---|---|
| 예약 첫 요청의 전송 지연 p99 (ms) | 347.89 (200 이상이면 무효) |
| 누락된 요청 | 0 (1건 이상이면 무효) |
| 로그인 p50 / p99 (ms) | 33 / 601.24 |
| 로그인하지 못한 사용자 | 0 (1명 이상이면 무효) |
| 가상 사용자 최대 수 | 16765 |
| 부하 발생기의 메모리 최댓값 (GB) | 9.26 |

## 정합성 검증

| 항목 | 값 |
|---|---|
| DB의 확정 예약 수 | 750 |
| 번복된 예약 수 | 0 |
| 기록된 응답 수 | 33586 |
| 기록에 등장한 사용자 | 10000 |
| 확정을 가진 사용자(기록 기준) | 750 |
| 결과를 모르는 (사용자, 반) | 0 |
| 위반 | 0건 |

## 관찰

(사람이 적는다)

## 가상 데이터 설정

```toml
# 한 단지에 접속자가 몰리는 극한을 재기 위한 가상 데이터. 좌석은 phase1_base와 같다(750석).
seed = 42
complexes = 1
users_per_complex = 12000       # 한 단지에 몰리는 극한을 재기 위한 계정 수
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
