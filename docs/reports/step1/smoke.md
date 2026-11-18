# 부하 테스트 보고서 — step1 / smoke

**결과: 통과**

## 실행 조건

| 항목 | 값 |
|---|---|
| 실행 시각 (UTC) | 2026-11-18 08:17:49 |
| git 커밋 | 6d2bdb9 |
| 대상 | step1 |
| 동시 접속자 | 1500 (기본값) |
| 평소 트래픽 | 초당 50 (기본값)건 |
| 부하 발생기 | k6 v2.4.0 (commit/dd9395906d, go1.27.3, linux/arm64) |
| 부하 발생기와 시스템 | 같은 장비에서 실행 |
| Docker에 할당된 자원 | CPU 14개, 메모리 15.7GB |

같은 장비의 Docker에서 잰 수치는 구성 간 비교용이며, 운영 성능의 추정치가 아니다.

## 시나리오 설정

```toml
# step 1의 기본 가상 데이터. 실제 장애 사례의 단지 모양이다(PLAN.md 4장).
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

## 부하 결과

| 지표 | 값 |
|---|---|
| 전체 요청 수 | 10607 |
| 요청 실패율 | 0.000% |
| 응답 시간 p50 / p95 / p99 (ms) | 0.27 / 1.03 / 2.42 |
| background 요청 수 | 1301 |
| background 응답 시간 p99 (ms) | 3.27 |
| browse 요청 수 | 7801 |
| browse 응답 시간 p99 (ms) | 1.70 |
| reserve 요청 수 | 1500 |
| reserve 응답 시간 p99 (ms) | 3.47 |
| 예약 첫 요청의 전송 지연 p99 (ms) | 22.14 |
| 누락된 요청 | 0 |
| 임계값 | 모두 통과 |

## 정합성 검증

| 항목 | 값 |
|---|---|
| 확정 예약 수 | 0 |
| 번복된 예약 수 | 0 |
| 부하 발생기가 받은 성공 응답 수 | 기록 없음 |
| 위반 | 0건 |
