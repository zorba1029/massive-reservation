# 측정 보고서 — phase1 / d-loadgen3-1500

**결과: 유효, 정합성 통과**

## 실행 조건

| 항목 | 값 |
|---|---|
| 실행 시각 (UTC) | 2026-11-20 07:10:10 |
| git 커밋 | 03dcba3 (커밋하지 않은 변경 있음) |
| 구성 | L1 |
| 가상 데이터 설정 | scenarios/phase1_base.toml |
| 부하 발생기 | k6 v2.4.0 (commit/dd9395906d, go1.27.3, linux/arm64) |
| 부하 발생기와 시스템 | 같은 장비에서 실행 |
| Docker에 할당된 자원 | CPU 14개, 메모리 15.7GB |
| DB 데이터 위치 | 프로젝트 폴더(바인드 마운트) |
| 이미지 | grafana/grafana:13.3.1 grafana/k6:2.4.0 massive-reservation-dev mysql:8.4 node:24-slim prom/mysqld-exporter:v0.21.0 prom/prometheus:v3.16.0 |

같은 장비의 Docker에서 잰 수치는 구성 간 비교용이며, 운영 성능의 추정치가 아니다.

### 부하 설정 (모두 [가정])

| 설정 | 값 |
|---|---|
| `users` | 1500 |
| `complexes` | 1 |
| `rush_complexes` | 1 |
| `users_per_complex` | 3500 |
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
| `steady_prealloc_ms` | 1500 |
| `browse` | true |
| `reserve` | true |
| `background` | true |
| 초당 조회 수 | 300 |
| 실행 ID | rmwon0ss5 |

## 사용자 관점

| 지표 | 값 |
|---|---|
| 확정을 얻은 사용자 비율(취소 전) | 49.87% |
| 오픈부터 최종 결과까지 p50 / p95 / p99 (ms) | 701.5 / 9614 / 10646 |
| 첫 요청부터 최종 결과까지 p50 / p95 / p99 (ms) | 4.32 / 9.45 / 12.79 |
| 결과를 모르는 (사용자, 반) 수 | 0 |

오픈부터 최종 결과까지의 시간에는 사용자의 도착 시각(오픈 후 최대 11초)이 들어 있다. 사용자가 기다린 시간은 첫 요청부터 잰 값이다.

### 버튼을 누른 뒤 결과까지 기다린 시간 (ms)

| 대상 | 최소 | 평균 | 중간값 | p95 | p99 | 최대 |
|---|---|---|---|---|---|---|
| 자리를 잡은 사용자 | 0.61 | 4.94 | 4.34 | 9.6 | 13.81 | 19.13 |
| 희망 반이 모두 실패한 사용자 | 0.66 | 4.67 | 4.27 | 9.32 | 11.56 | 16.17 |
| 전체 | 0.61 | 4.8 | 4.32 | 9.45 | 12.79 | 19.13 |

첫 예약 요청을 보낸 순간부터 잰다. 희망 반을 차례로 시도한 시간이 모두 들어 있다. 부하 발생기와 서버가 같은 장비에 있어 통신 시간은 거의 없다.

### 예약 응답의 종류

| 응답 | 건수 | 비율 |
|---|---|---|
| `SOLD_OUT` | 2857 | 77.59% |
| `CONFIRMED` | 825 | 22.41% |

## 요청 관점

| 흐름 | 요청 수 | p50 / p95 / p99 (ms) | 실패율(5xx, 응답 없음) |
|---|---|---|---|
| background | 5000 | 0.76 / 3.01 / 4.46 | 0% |
| browse | 32488 | 0.92 / 2.07 / 3.21 | 0% |
| reserve | 3723 | 1.09 / 4.35 / 7.25 | 0% |

## 평소 서비스 (불변 조건 5)

| 구간 | p99 (ms) | 실패율 |
|---|---|---|
| 로그인 구간 | 2.05 | 0% |
| 오픈 전(조용한 구간) | 4.52 | 0% |
| 폭주 구간(오픈 후 15초) | 4.13 | 0% |
| 그 뒤 | 4.72 | 0% |

폭주 구간 p99 ÷ 오픈 전 p99: **0.91배**

## 서버

| 지표 | 값 |
|---|---|
| 연결 대기 p99의 최댓값, 풀 `default` (ms) | 3.84 |
| 서버가 잰 응답 p99의 최댓값, `reserve` (ms) | 40.9 |
| 서버가 잰 응답 p99의 최댓값, `other` (ms) | 24.94 |
| 서버가 잰 응답 p99의 최댓값, `browse` (ms) | 5 |
| 서버가 잰 응답 p99의 최댓값, `background` (ms) | 5 |
| MySQL 연결 수 최댓값 | 24 |
| 실행 중인 MySQL 스레드 최댓값 | 8 |
| 행 잠금 대기 횟수 | 181 |
| 행 잠금 대기 시간 합 (ms) | 278 |
| MySQL 쿼리 수 | 193275 |

p99의 최댓값은 5초 창으로 잰 p99 가운데 가장 큰 값이다. 서버의 응답 시간 구간이 3초까지만 나뉘어 있어 그보다 느린 응답은 3초로 보인다.

**서버가 잰 응답 시간은 폭주의 첫 순간을 놓친다.** 측정마다 API를 다시 띄우는데, Prometheus는 새로 생긴 지표의 첫 값을 증가분으로 세지 않는다. 응답 시간은 위의 사용자 쪽 수치를 기준으로 본다. 연결 대기 시간은 API가 뜰 때부터 지표가 있어 이 문제가 없다.

### 서버가 센 판정 결과

| 작업/결과 | 건수 |
|---|---|
| `cancel/BUSY` | 0 |
| `cancel/CANCELLED` | 41 |
| `cancel/CLOSED` | 0 |
| `cancel/FORBIDDEN` | 0 |
| `cancel/IDEMPOTENCY_KEY_REUSED` | 0 |
| `cancel/INTERNAL` | 0 |
| `cancel/NOT_FOUND` | 0 |
| `cancel/REPLAYED` | 0 |
| `cancel/UNKNOWN` | 0 |
| `reserve/BUSY` | 0 |
| `reserve/CLOSED` | 0 |
| `reserve/CONFIRMED` | 786 |
| `reserve/DUPLICATE` | 0 |
| `reserve/FORBIDDEN` | 0 |
| `reserve/IDEMPOTENCY_KEY_REUSED` | 0 |
| `reserve/INTERNAL` | 0 |
| `reserve/LIMIT_EXCEEDED` | 0 |
| `reserve/NOT_FOUND` | 0 |
| `reserve/NOT_OPEN` | 0 |
| `reserve/REPLAYED` | 39 |
| `reserve/SOLD_OUT` | 2857 |
| `reserve/TIME_CONFLICT` | 0 |
| `reserve/UNKNOWN` | 0 |

## 부하 발생기

| 지표 | 값 |
|---|---|
| 예약 첫 요청의 전송 지연 p99 (ms) | 4.02 (200 이상이면 무효) |
| 누락된 요청 | 0 (1건 이상이면 무효) |
| 로그인 p50 / p99 (ms) | 11.31 / 15.14 |
| 로그인하지 못한 사용자 | 0 (1명 이상이면 무효) |
| 가상 사용자 최대 수 | 2078 |
| 부하 발생기의 메모리 최댓값 (GB) | 1.05 |

## 정합성 검증

| 항목 | 값 |
|---|---|
| DB의 확정 예약 수 | 745 |
| 번복된 예약 수 | 0 |
| 기록된 응답 수 | 3723 |
| 기록에 등장한 사용자 | 1500 |
| 확정을 가진 사용자(기록 기준) | 745 |
| 결과를 모르는 (사용자, 반) | 0 |
| 위반 | 0건 |

## 관찰

(사람이 적는다)

## 가상 데이터 설정

```toml
# phase 1의 기본 가상 데이터. 실제 장애 사례의 단지 모양이다(PLAN.md 4장).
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
