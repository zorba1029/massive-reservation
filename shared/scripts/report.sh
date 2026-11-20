#!/usr/bin/env bash
# 부하 테스트 결과 보고서를 만든다. dev 컨테이너 안에서 실행한다.
# 사용법: report.sh <phase> <name>
# 입력: <phase>/out/summary.json(k6), <phase>/out/verify.json(정합성 검증), <phase>의 시나리오 설정 파일
# 출력: <phase>/notes/reports/<name>.md
set -euo pipefail

phase="${1:?phase가 필요하다 (예: phase1)}"
name="${2:?보고서 이름이 필요하다 (예: smoke)}"
root="/workspace/$phase"
summary="$root/out/summary.json"
verify="$root/out/verify.json"
scenario="$root/${SCENARIO:-scenarios/phase1_base.toml}"
out_dir="$root/notes/reports"
out="$out_dir/$name.md"

if [ ! -s "$scenario" ]; then
  echo "시나리오 설정 파일이 없거나 비어 있다: $scenario" >&2
  exit 1
fi
mkdir -p "$out_dir"

# 부하 테스트나 검증이 결과 파일을 남기지 못했어도 보고서는 "실패"로 남긴다.
# 그래야 이전 실행의 "통과" 보고서가 그대로 남아 있는 일이 없다.
missing=""
[ -s "$summary" ] || missing="부하 테스트 결과(summary.json)"
if [ ! -s "$verify" ]; then
  missing="${missing:+$missing, }정합성 검증 결과(verify.json)"
fi

# metric <이름> <필드>: k6 요약에서 값 하나를 꺼낸다.
metric() {
  if [ ! -s "$summary" ]; then echo "없음"; return; fi
  jq -r --arg m "$1" --arg f "$2" '.metrics[$m].values[$f] // "없음"' "$summary"
}

# 소수 둘째 자리까지 표시한다.
num() {
  if [ "$1" = "없음" ]; then echo "없음"; else printf '%.2f' "$1"; fi
}

failed_thresholds=""
if [ -s "$summary" ]; then
  failed_thresholds=$(jq -r '[.metrics | to_entries[] | select(.value.thresholds != null)
    | .key as $m | .value.thresholds | to_entries[] | select(.value.ok == false) | "\($m): \(.key)"] | join(", ")' "$summary")
fi
violations="없음"; confirmed="없음"; revoked="없음"; client_successes="없음"
if [ -s "$verify" ]; then
  violations=$(jq -r '.violations | length' "$verify")
  confirmed=$(jq -r '.confirmed_total' "$verify")
  revoked=$(jq -r '.revoked_total' "$verify")
  client_successes=$(jq -r '.client.requests // "기록 없음"' "$verify")
fi

if [ -z "$missing" ] && [ -z "$failed_thresholds" ] && [ "$violations" = "0" ]; then
  verdict="통과"
else
  verdict="실패"
fi

cpus=$(nproc)
mem_gb=$(awk '/MemTotal/ {printf "%.1f", $2 / 1024 / 1024}' /proc/meminfo)
failure_rate=$(metric http_req_failed rate)
if [ "$failure_rate" != "없음" ]; then
  failure_rate=$(awk -v r="$failure_rate" 'BEGIN {printf "%.3f%%", r * 100}')
fi

{
  echo "# 부하 테스트 보고서 — $phase / $name"
  echo
  echo "**결과: $verdict**"
  echo
  if [ -n "$missing" ]; then
    echo "결과 파일이 만들어지지 않았다: $missing. 해당 단계가 중간에 실패했다."
    echo
  fi
  echo "## 실행 조건"
  echo
  echo "| 항목 | 값 |"
  echo "|---|---|"
  echo "| 실행 시각 (UTC) | $(date -u '+%Y-%m-%d %H:%M:%S') |"
  echo "| git 커밋 | ${GIT_COMMIT:-알 수 없음} |"
  echo "| 대상 | ${PHASE:-$phase} |"
  echo "| 동시 접속자 | ${USERS:-1500 (기본값)} |"
  echo "| 평소 트래픽 | 초당 ${BG_RPS:-50 (기본값)}건 |"
  echo "| 부하 발생기 | ${K6_VERSION:-k6} |"
  echo "| 부하 발생기와 시스템 | ${LOADGEN_PLACEMENT:-같은 장비에서 실행} |"
  echo "| Docker에 할당된 자원 | CPU ${cpus}개, 메모리 ${mem_gb}GB |"
  echo
  echo "같은 장비의 Docker에서 잰 수치는 구성 간 비교용이며, 운영 성능의 추정치가 아니다."
  echo
  echo "## 시나리오 설정"
  echo
  echo '```toml'
  cat "$scenario"
  echo '```'
  echo
  echo "## 부하 결과"
  echo
  echo "| 지표 | 값 |"
  echo "|---|---|"
  echo "| 전체 요청 수 | $(metric http_reqs count) |"
  echo "| 요청 실패율 | $failure_rate |"
  echo "| 응답 시간 p50 / p95 / p99 (ms) | $(num "$(metric http_req_duration med)") / $(num "$(metric http_req_duration 'p(95)')") / $(num "$(metric http_req_duration 'p(99)')") |"
  for kind in background browse reserve; do
    echo "| $kind 요청 수 | $(metric "http_reqs{traffic:$kind}" count) |"
    echo "| $kind 응답 시간 p99 (ms) | $(num "$(metric "http_req_duration{traffic:$kind}" 'p(99)')") |"
  done
  echo "| 예약 첫 요청의 전송 지연 p99 (ms) | $(num "$(metric send_lag_ms 'p(99)')") |"
  echo "| 누락된 요청 | $(metric dropped_iterations count) |"
  if [ ! -s "$summary" ]; then
    echo "| 임계값 | 없음 |"
  else
    echo "| 임계값 | ${failed_thresholds:+실패: }${failed_thresholds:-모두 통과} |"
  fi
  echo
  echo "## 정합성 검증"
  echo
  echo "| 항목 | 값 |"
  echo "|---|---|"
  echo "| 확정 예약 수 | $confirmed |"
  echo "| 번복된 예약 수 | $revoked |"
  echo "| 부하 발생기가 기록한 응답 수 | $client_successes |"
  echo "| 위반 | ${violations}건 |"
  if [ -s "$verify" ] && [ "$violations" != "0" ]; then
    echo
    echo "### 위반 목록"
    echo
    jq -r '.violations[] | "- `\(.check)` (단지 \(.complex_id)): \(.detail)"' "$verify"
  fi
} > "$out"

echo "보고서: $phase/notes/reports/$name.md ($verdict)"
[ "$verdict" = "통과" ]
