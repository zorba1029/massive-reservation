#!/usr/bin/env bash
# 측정 구간의 서버 지표를 Prometheus에서 읽어 JSON으로 쓴다. dev 컨테이너 안에서 실행한다.
# 사용법: server-metrics.sh <시작 시각(초)> <끝 시각(초)> <출력 파일>
# 값을 읽지 못한 항목은 null로 둔다(보고서가 "없음"으로 적는다).
set -euo pipefail

start="${1:?시작 시각(초)이 필요하다}"
end="${2:?끝 시각(초)이 필요하다}"
out="${3:?출력 파일이 필요하다}"
prom="${PROMETHEUS_URL:-http://prometheus:9090}"
window=$((end - start))
if [ "$window" -le 0 ]; then
  echo "측정 구간이 비어 있다: $start ~ $end" >&2
  exit 1
fi
range="${window}s"

# query <PromQL>: 끝 시각 기준의 결과 배열을 돌려준다. 실패하면 빈 배열.
query() {
  curl -sS -G --max-time 10 "$prom/api/v1/query" \
    --data-urlencode "query=$1" --data-urlencode "time=$end" 2>/dev/null \
    | jq -c 'if .status == "success" then .data.result else [] end' 2>/dev/null || echo '[]'
}

# 구간의 증가량. Prometheus가 구간 끝을 보간해 소수로 돌려주므로 반올림한다.
count() {
  scalar "$1" | jq -c 'if . == null then null else round end'
}

# 값 하나(라벨 없음). 없거나 NaN이면 null.
scalar() {
  query "$1" | jq -c '(.[0].value[1] // null) | if . == null or . == "NaN" then null else tonumber end'
}

# 라벨 하나로 묶은 값들을 {라벨: 값} 객체로.
by_label() {
  query "$2" | jq -c --arg l "$1" \
    '[.[] | select(.value[1] != "NaN") | {key: (.metric[$l] // "(없음)"), value: (.value[1] | tonumber)}] | from_entries'
}

# 구간 안에서 5초 창으로 잰 p99의 최댓값. 폭주는 수 초 안에 끝나므로 구간 전체의 p99로는 묻힌다.
peak_p99() {
  echo "max_over_time((histogram_quantile(0.99, sum by ($1) (rate($2[5s]))))[$range:1s])"
}

pool=$(by_label pool "$(peak_p99 'le, pool' db_pool_acquire_duration_seconds_bucket)")
http=$(by_label traffic "$(peak_p99 'le, traffic' http_request_duration_seconds_bucket)")
# 판정 결과 건수는 증가분(increase)이 아니라 끝 시점의 누적값으로 읽는다. 측정마다 API를 다시 띄우므로
# 누적값이 곧 이 측정의 건수다. Prometheus는 새로 생긴 지표의 첫 값을 증가분으로 세지 않아서,
# 첫 1초에 몰리는 폭주의 대부분이 increase에서는 빠진다.
outcomes=$(query "sum by (op, outcome) (reservation_outcomes_total)" \
  | jq -c '[.[] | {key: "\(.metric.op)/\(.metric.outcome)", value: (.value[1] | tonumber | round)}] | from_entries')

jq -n \
  --argjson t0 "$start" --argjson t1 "$end" \
  --argjson pool "$pool" --argjson http "$http" --argjson outcomes "$outcomes" \
  --argjson connected "$(scalar "max_over_time(mysql_global_status_threads_connected[$range])")" \
  --argjson running "$(scalar "max_over_time(mysql_global_status_threads_running[$range])")" \
  --argjson lock_waits "$(count "increase(mysql_global_status_innodb_row_lock_waits[$range])")" \
  --argjson lock_time "$(count "increase(mysql_global_status_innodb_row_lock_time[$range])")" \
  --argjson queries "$(count "increase(mysql_global_status_queries[$range])")" \
  '{
    start_s: $t0, end_s: $t1,
    pool_acquire_p99_s: $pool,
    http_p99_s_by_traffic: $http,
    outcomes: $outcomes,
    mysql_threads_connected_max: $connected,
    mysql_threads_running_max: $running,
    innodb_row_lock_waits: $lock_waits,
    innodb_row_lock_time_ms: $lock_time,
    queries: $queries
  }' > "$out"

echo "서버 지표: $out (구간 ${window}초)"
