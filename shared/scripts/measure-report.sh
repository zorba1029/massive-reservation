#!/usr/bin/env bash
# 측정 한 번(make measure)의 보고서를 만든다. dev 컨테이너 안에서 실행한다.
# 사용법: measure-report.sh <phase> <name>
# 입력 (RUN_DIR, 기본 <phase>/out): summary.json(k6), events.jsonl(응답 기록과 실행 정보),
#       verify.json(정합성 검증), server.json(서버 지표)
# 출력: <phase>/notes/reports/<name>.md 와 <RUN_DIR>/runs/<name>.json(수치. make summary가 읽는다)
#
# 실패로 보는 것은 두 가지뿐이다: 무효인 실행(부하 발생기가 밀림, 기록 누락 등)과 정합성 위반.
# 응답이 느린 것은 측정 결과이지 실패가 아니다.
set -euo pipefail

phase="${1:?phase가 필요하다 (예: phase1)}"
name="${2:?보고서 이름이 필요하다 (예: l1-1500-1)}"
root="/workspace/$phase"
run_dir="${RUN_DIR:-$root/out}"
report_dir="${REPORT_DIR:-$root/notes/reports}"
scenario="$root/${SCENARIO:-scenarios/phase1_base.toml}"
out="$report_dir/$name.md"
run_json="$run_dir/runs/$name.json"
mkdir -p "$report_dir" "$run_dir/runs"

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

# 입력 파일이 없거나 JSON이 아니면 null로 본다.
load() {
  if [ -s "$1" ] && jq -e . "$1" > /dev/null 2>&1; then cp "$1" "$2"; else echo null > "$2"; fi
}
load "$run_dir/summary.json" "$tmp/summary.json"
load "$run_dir/verify.json" "$tmp/verify.json"
load "$run_dir/server.json" "$tmp/server.json"

events="$run_dir/events.jsonl"
event_count=0
echo null > "$tmp/meta.json"
if [ -s "$events" ]; then
  event_count=$(grep -c '^{"evt"' "$events" || true)
  (grep -m1 '^{"meta"' "$events" || true) | jq -c '.meta // null' > "$tmp/meta.raw" 2>/dev/null || true
  [ -s "$tmp/meta.raw" ] && cp "$tmp/meta.raw" "$tmp/meta.json"
fi

images=$(grep -E '^\s+image:' "$root/docker-compose.yml" | sed -E 's/^\s+image:\s*//' | sort -u | paste -sd ' ' -)

# 부하 발생기(k6 컨테이너)의 메모리 최댓값(GB). 측정 중에 Makefile이 2초마다 한 줄씩 남긴다
# (docker stats의 MemUsage, 예: "1.234GiB / 15.66GiB").
k6_mem=""
if [ -s "$run_dir/loadgen-stats.txt" ]; then
  k6_mem=$(awk '{ v = $1; n = v + 0;
      if (v ~ /GiB/) g = n; else if (v ~ /MiB/) g = n / 1024; else if (v ~ /KiB/) g = n / 1048576; else g = 0;
      if (g > max) max = g } END { if (NR > 0) printf "%.2f", max }' "$run_dir/loadgen-stats.txt")
fi

# ---- 수치를 한 파일로 모은다 ----
jq -n \
  --slurpfile s "$tmp/summary.json" --slurpfile v "$tmp/verify.json" \
  --slurpfile srv "$tmp/server.json" --slurpfile meta "$tmp/meta.json" \
  --argjson event_count "$event_count" --arg k6_mem "$k6_mem" \
  --arg name "$name" --arg phase "$phase" \
  --arg commit "${GIT_COMMIT:-알 수 없음}" --arg config_label "${CONFIG_LABEL:-L1}" \
  --arg k6 "${K6_VERSION:-k6}" --arg placement "${LOADGEN_PLACEMENT:-같은 장비에서 실행}" \
  --arg data_kind "${MYSQL_DATA_KIND:-프로젝트 폴더(바인드 마운트)}" \
  --arg images "$images" --arg scenario "${SCENARIO:-scenarios/phase1_base.toml}" \
  --arg cpus "$(nproc)" \
  --arg mem_gb "$(awk '/MemTotal/ {printf "%.1f", $2 / 1024 / 1024}' /proc/meminfo)" \
  --arg at "$(date -u '+%Y-%m-%d %H:%M:%S')" \
  '
  $s[0] as $s | $v[0] as $v | $srv[0] as $srv | $meta[0] as $meta |
  def m($n; $f): ($s | .metrics[$n].values[$f]?) // null;
  def trend($n): {p50: m($n; "med"), p95: m($n; "p(95)"), p99: m($n; "p(99)")};
  def spread($n): {min: m($n; "min"), avg: m($n; "avg"), p50: m($n; "med"), p95: m($n; "p(95)"), p99: m($n; "p(99)"), max: m($n; "max")};
  ($meta.config // null) as $cfg |
  # jq의 `//`는 false도 "없음"으로 본다. 예약 흐름을 끈 실행(false)을 켠 것으로 읽지 않도록 null만 가린다.
  (if $cfg == null or $cfg.reserve == null then true else $cfg.reserve end) as $reserve_on |
  # 예약 흐름을 끈 실행에서는 예약 관련 수치가 0이 아니라 "없음"이어야 한다.
  def ro(f): if $reserve_on then f else null end;
  (m("login_failed"; "count") // 0) as $login_failed |
  (m("script_errors"; "count") // 0) as $script_errors |
  m("send_lag_ms"; "p(99)") as $lag |
  (m("dropped_iterations"; "count") // 0) as $dropped |
  ([
    (if $s == null then "부하 결과 없음" else empty end),
    (if $meta == null then "실행 정보 없음(부하가 준비 단계에서 멈춤)" else empty end),
    (if $reserve_on and $event_count == 0 then "응답 기록 없음" else empty end),
    (if $v == null then "정합성 검증 결과 없음" else empty end),
    (if $reserve_on and $s != null and $lag == null then "전송 지연 기록 없음" else empty end),
    (if $reserve_on and $lag != null and $lag >= 200 then "부하 발생기가 밀림(전송 지연 p99 \($lag | round)ms)" else empty end),
    (if $dropped > 0 then "요청 누락 \($dropped)건" else empty end),
    (if $login_failed > 0 then "로그인 미완료(\($login_failed)명)" else empty end),
    (if $script_errors > 0 then "시나리오 예외 \($script_errors)건" else empty end),
    (if $reserve_on and $v != null and $cfg != null and (($v.client.users // 0) != $cfg.users)
       then "참여자 수 불일치(기록 \($v.client.users // 0)명, 설정 \($cfg.users)명)" else empty end)
  ]) as $reasons |
  ($v | if . == null then null else (.violations | length) end) as $violations |
  ($s | [(.metrics // {}) | to_entries[] | select(.key | startswith("reserve_code{code:"))
         | {key: (.key | ltrimstr("reserve_code{code:") | rtrimstr("}")), value: (.value.values.count // 0)}
         | select(.value > 0)] | from_entries) as $codes |
  {
    name: $name, phase: $phase, at_utc: $at, commit: $commit, config_label: $config_label,
    valid: ($reasons | length == 0), invalid_reasons: $reasons,
    violations: $violations,
    env: {k6: $k6, placement: $placement, data_kind: $data_kind, images: $images,
          scenario: $scenario, cpus: ($cpus | tonumber), mem_gb: ($mem_gb | tonumber)},
    meta: $meta,
    verify: $v,
    server: $srv,
    reserve_codes: $codes,
    # 첫 요청부터 결과까지 기다린 시간. 전체, 자리를 잡은 사용자, 희망 반이 모두 실패한 사용자.
    waits: {all: spread("wait_to_final_ms"), confirmed: spread("wait_to_confirm_ms"), gave_up: spread("wait_to_give_up_ms")},
    flows: {
      background: ({count: m("http_reqs{traffic:background}"; "count"), fail_rate: m("http_req_failed{traffic:background}"; "rate")} + trend("http_req_duration{traffic:background}")),
      browse: ({count: m("http_reqs{traffic:browse}"; "count"), fail_rate: m("http_req_failed{traffic:browse}"; "rate")} + trend("http_req_duration{traffic:browse}")),
      reserve: ro({count: m("http_reqs{traffic:reserve}"; "count"), fail_rate: m("http_req_failed{traffic:reserve}"; "rate")} + trend("http_req_duration{traffic:reserve}"))
    },
    background_by_period: {
      login: {p99: m("http_req_duration{traffic:background,period:login}"; "p(99)"), fail_rate: m("http_req_failed{traffic:background,period:login}"; "rate")},
      pre: {p99: m("http_req_duration{traffic:background,period:pre}"; "p(99)"), fail_rate: m("http_req_failed{traffic:background,period:pre}"; "rate")},
      rush: {p99: m("http_req_duration{traffic:background,period:rush}"; "p(99)"), fail_rate: m("http_req_failed{traffic:background,period:rush}"; "rate")},
      post: {p99: m("http_req_duration{traffic:background,period:post}"; "p(99)"), fail_rate: m("http_req_failed{traffic:background,period:post}"; "rate")}
    },
    # 폭주하는 단지(hot)와 그렇지 않은 단지(calm)의 평소 트래픽. 단지가 여럿이고 일부만 폭주할 때 의미가 있다.
    background_by_hot: {
      hot: {pre_p99: m("http_req_duration{traffic:background,period:pre,hot:yes}"; "p(99)"), rush_p99: m("http_req_duration{traffic:background,period:rush,hot:yes}"; "p(99)"), rush_fail_rate: m("http_req_failed{traffic:background,period:rush,hot:yes}"; "rate")},
      # 모든 단지가 폭주하면 폭주하지 않는 단지가 없다. 0이 아니라 "없음"으로 남긴다.
      calm: (if (($cfg.complexes // 1) <= ($cfg.rush_complexes // ($cfg.complexes // 1))) then null else {pre_p99: m("http_req_duration{traffic:background,period:pre,hot:no}"; "p(99)"), rush_p99: m("http_req_duration{traffic:background,period:rush,hot:no}"; "p(99)"), rush_fail_rate: m("http_req_failed{traffic:background,period:rush,hot:no}"; "rate")} end)
    },
    loadgen: {send_lag_p99_ms: ro($lag), dropped: $dropped, login_failed: $login_failed,
              login_p50_ms: m("login_ms"; "med"), login_p99_ms: m("login_ms"; "p(99)"),
              vus_max: m("vus_max"; "max"), k6_mem_max_gb: ($k6_mem | if . == "" then null else tonumber end)},
    # make summary가 실행끼리 비교하는 수치.
    metrics: {
      "확정을 얻은 사용자 비율(취소 전)": m("user_confirmed"; "rate"),
      "오픈부터 최종 결과까지 p50 (ms)": m("time_to_final_ms"; "med"),
      "오픈부터 최종 결과까지 p95 (ms)": m("time_to_final_ms"; "p(95)"),
      "오픈부터 최종 결과까지 p99 (ms)": m("time_to_final_ms"; "p(99)"),
      "첫 요청부터 최종 결과까지 p50 (ms)": m("wait_to_final_ms"; "med"),
      "첫 요청부터 최종 결과까지 p95 (ms)": m("wait_to_final_ms"; "p(95)"),
      "첫 요청부터 최종 결과까지 p99 (ms)": m("wait_to_final_ms"; "p(99)"),
      "자리를 잡은 사용자의 대기, 최소 (ms)": m("wait_to_confirm_ms"; "min"),
      "자리를 잡은 사용자의 대기, 평균 (ms)": m("wait_to_confirm_ms"; "avg"),
      "자리를 잡은 사용자의 대기, 중간값 (ms)": m("wait_to_confirm_ms"; "med"),
      "자리를 잡은 사용자의 대기, p99 (ms)": m("wait_to_confirm_ms"; "p(99)"),
      "자리를 잡은 사용자의 대기, 최대 (ms)": m("wait_to_confirm_ms"; "max"),
      "예약 응답 p50 (ms)": ro(m("http_req_duration{traffic:reserve}"; "med")),
      "예약 응답 p99 (ms)": ro(m("http_req_duration{traffic:reserve}"; "p(99)")),
      "예약 요청 실패율": ro(m("http_req_failed{traffic:reserve}"; "rate")),
      "조회 응답 p99 (ms)": m("http_req_duration{traffic:browse}"; "p(99)"),
      "평소 트래픽 p99, 오픈 전 (ms)": m("http_req_duration{traffic:background,period:pre}"; "p(99)"),
      "평소 트래픽 p99, 폭주 구간 (ms)": m("http_req_duration{traffic:background,period:rush}"; "p(99)"),
      "평소 트래픽 실패율, 폭주 구간": m("http_req_failed{traffic:background,period:rush}"; "rate"),
      "연결 대기 p99의 최댓값 (ms)": ($srv | if . == null then null else ([.pool_acquire_p99_s[]?] | max | if . == null then null else . * 1000 end) end),
      "실행 중인 MySQL 스레드 최댓값": ($srv.mysql_threads_running_max? // null),
      "행 잠금 대기 횟수": ($srv.innodb_row_lock_waits? // null),
      "행 잠금 대기 시간 (ms)": ($srv.innodb_row_lock_time_ms? // null),
      "MySQL 쿼리 수": ($srv.queries? // null),
      "DB의 확정 예약 수": ($v.confirmed_total? // null),
      "결과를 모르는 (사용자, 반) 수": ($v.client.uncertain_pairs? // null),
      "전송 지연 p99 (ms)": ro($lag)
    }
  }' > "$run_json"

# ---- 보고서 ----
{
  jq -r '
    def n: if . == null then "없음" elif (. | type) == "number" then (. * 100 | round / 100 | tostring) else tostring end;
    def pct: if . == null then "없음" else "\(. * 10000 | round / 100)%" end;
    def trio: "\(.p50 | n) / \(.p95 | n) / \(.p99 | n)";
    . as $r |
    "# 측정 보고서 — \(.phase) / \(.name)",
    "",
    "**결과: \(if .valid then "유효" else "무효 (\(.invalid_reasons | join(", ")))" end), 정합성 \(if .violations == null then "확인하지 못함" elif .violations == 0 then "통과" else "위반 \(.violations)건" end)**",
    "",
    (if (.valid | not) or .violations != 0 then "이 실행의 성능 수치는 **무효**다. 아래 표는 원인을 찾는 데만 쓴다.", "" else empty end),
    "## 실행 조건",
    "",
    "| 항목 | 값 |",
    "|---|---|",
    "| 실행 시각 (UTC) | \(.at_utc) |",
    "| git 커밋 | \(.commit) |",
    "| 구성 | \(.config_label) |",
    "| 가상 데이터 설정 | \(.env.scenario) |",
    "| 부하 발생기 | \(.env.k6) |",
    "| 부하 발생기와 시스템 | \(.env.placement) |",
    "| Docker에 할당된 자원 | CPU \(.env.cpus)개, 메모리 \(.env.mem_gb)GB |",
    "| DB 데이터 위치 | \(.env.data_kind) |",
    "| 이미지 | \(.env.images) |",
    "",
    "같은 장비의 Docker에서 잰 수치는 구성 간 비교용이며, 운영 성능의 추정치가 아니다.",
    "",
    "### 부하 설정 (모두 [가정])",
    "",
    (if .meta == null then "실행 정보가 없다." else
      "| 설정 | 값 |", "|---|---|",
      (.meta.config | to_entries[] | "| `\(.key)` | \(.value) |"),
      "| 초당 조회 수 | \(.meta.browse_rps) |",
      "| 실행 ID | \(.meta.run_id) |"
    end),
    "",
    "## 사용자 관점",
    "",
    "| 지표 | 값 |",
    "|---|---|",
    "| 확정을 얻은 사용자 비율(취소 전) | \(.metrics["확정을 얻은 사용자 비율(취소 전)"] | pct) |",
    "| 오픈부터 최종 결과까지 p50 / p95 / p99 (ms) | \(.metrics["오픈부터 최종 결과까지 p50 (ms)"] | n) / \(.metrics["오픈부터 최종 결과까지 p95 (ms)"] | n) / \(.metrics["오픈부터 최종 결과까지 p99 (ms)"] | n) |",
    "| 첫 요청부터 최종 결과까지 p50 / p95 / p99 (ms) | \(.metrics["첫 요청부터 최종 결과까지 p50 (ms)"] | n) / \(.metrics["첫 요청부터 최종 결과까지 p95 (ms)"] | n) / \(.metrics["첫 요청부터 최종 결과까지 p99 (ms)"] | n) |",
    "| 결과를 모르는 (사용자, 반) 수 | \(.metrics["결과를 모르는 (사용자, 반) 수"] | n) |",
    "",
    "오픈부터 최종 결과까지의 시간에는 사용자의 도착 시각(오픈 후 최대 11초)이 들어 있다. 사용자가 기다린 시간은 첫 요청부터 잰 값이다.",
    "",
    "### 버튼을 누른 뒤 결과까지 기다린 시간 (ms)",
    "",
    "| 대상 | 최소 | 평균 | 중간값 | p95 | p99 | 최대 |",
    "|---|---|---|---|---|---|---|",
    "| 자리를 잡은 사용자 | \(.waits.confirmed | [.min, .avg, .p50, .p95, .p99, .max] | map(n) | join(" | ")) |",
    "| 희망 반이 모두 실패한 사용자 | \(.waits.gave_up | [.min, .avg, .p50, .p95, .p99, .max] | map(n) | join(" | ")) |",
    "| 전체 | \(.waits.all | [.min, .avg, .p50, .p95, .p99, .max] | map(n) | join(" | ")) |",
    "",
    "첫 예약 요청을 보낸 순간부터 잰다. 희망 반을 차례로 시도한 시간이 모두 들어 있다. 부하 발생기와 서버가 같은 장비에 있어 통신 시간은 거의 없다.",
    "",
    "### 예약 응답의 종류",
    "",
    (if (.reserve_codes | length) == 0 then "예약 응답이 없다." else
      "| 응답 | 건수 | 비율 |", "|---|---|---|",
      ((.reserve_codes | add) as $total | .reserve_codes | to_entries | sort_by(-.value)[] | "| `\(.key)` | \(.value) | \(.value / $total | pct) |")
    end),
    "",
    "## 요청 관점",
    "",
    "| 흐름 | 요청 수 | p50 / p95 / p99 (ms) | 실패율(5xx, 응답 없음) |",
    "|---|---|---|---|",
    (.flows | to_entries[] | select(.value != null) | "| \(.key) | \(.value.count | n) | \(.value | trio) | \(.value.fail_rate | pct) |"),
    "",
    "## 평소 서비스 (불변 조건 5)",
    "",
    "| 구간 | p99 (ms) | 실패율 |",
    "|---|---|---|",
    "| 로그인 구간 | \(.background_by_period.login.p99 | n) | \(.background_by_period.login.fail_rate | pct) |",
    "| 오픈 전(조용한 구간) | \(.background_by_period.pre.p99 | n) | \(.background_by_period.pre.fail_rate | pct) |",
    "| 폭주 구간(오픈 후 15초) | \(.background_by_period.rush.p99 | n) | \(.background_by_period.rush.fail_rate | pct) |",
    "| 그 뒤 | \(.background_by_period.post.p99 | n) | \(.background_by_period.post.fail_rate | pct) |",
    "",
    ((.background_by_period.pre.p99) as $pre | (.background_by_period.rush.p99) as $rush |
      if $pre == null or $rush == null or $pre == 0 then "폭주 구간 p99 ÷ 오픈 전 p99: 없음"
      else "폭주 구간 p99 ÷ 오픈 전 p99: **\($rush / $pre | n)배**" end),
    "",
    (if ((.meta.config.complexes // 1) > 1) then
      "### 폭주하는 단지와 그렇지 않은 단지 (불변 조건 4)", "",
      "단지 \(.meta.config.complexes)개 가운데 \(.meta.config.rush_complexes)개가 예약 폭주를 냈다.", "",
      "| 평소 트래픽 | 오픈 전 p99 (ms) | 폭주 구간 p99 (ms) | 폭주 구간 실패율 |", "|---|---|---|---|",
      "| 폭주하는 단지 | \(.background_by_hot.hot.pre_p99 | n) | \(.background_by_hot.hot.rush_p99 | n) | \(.background_by_hot.hot.rush_fail_rate | pct) |",
      "| 폭주하지 않는 단지 | \(.background_by_hot.calm.pre_p99 | n) | \(.background_by_hot.calm.rush_p99 | n) | \(.background_by_hot.calm.rush_fail_rate | pct) |",
      ""
    else empty end),
    "## 서버",
    "",
    (if .server == null then "서버 지표를 읽지 못했다." else
      "| 지표 | 값 |", "|---|---|",
      (.server.pool_acquire_p99_s | to_entries[] | "| 연결 대기 p99의 최댓값, 풀 `\(.key)` (ms) | \(.value * 1000 | n) |"),
      (.server.http_p99_s_by_traffic | to_entries[] | "| 서버가 잰 응답 p99의 최댓값, `\(.key)` (ms) | \(.value * 1000 | n) |"),
      "| MySQL 연결 수 최댓값 | \(.server.mysql_threads_connected_max | n) |",
      "| 실행 중인 MySQL 스레드 최댓값 | \(.server.mysql_threads_running_max | n) |",
      "| 행 잠금 대기 횟수 | \(.server.innodb_row_lock_waits | n) |",
      "| 행 잠금 대기 시간 합 (ms) | \(.server.innodb_row_lock_time_ms | n) |",
      "| MySQL 쿼리 수 | \(.server.queries | n) |",
      "",
      "p99의 최댓값은 5초 창으로 잰 p99 가운데 가장 큰 값이다. 서버의 응답 시간 구간이 3초까지만 나뉘어 있어 그보다 느린 응답은 3초로 보인다.",
      "",
      "**서버가 잰 응답 시간은 폭주의 첫 순간을 놓친다.** 측정마다 API를 다시 띄우는데, Prometheus는 새로 생긴 지표의 첫 값을 증가분으로 세지 않는다. 응답 시간은 위의 사용자 쪽 수치를 기준으로 본다. 연결 대기 시간은 API가 뜰 때부터 지표가 있어 이 문제가 없다.",
      "",
      "### 서버가 센 판정 결과",
      "",
      (if (.server.outcomes | length) == 0 then "판정 결과가 없다." else
        "| 작업/결과 | 건수 |", "|---|---|",
        (.server.outcomes | to_entries | sort_by(.key)[] | "| `\(.key)` | \(.value) |")
      end)
    end),
    "",
    "## 부하 발생기",
    "",
    "| 지표 | 값 |",
    "|---|---|",
    "| 예약 첫 요청의 전송 지연 p99 (ms) | \(.loadgen.send_lag_p99_ms | n) (200 이상이면 무효) |",
    "| 누락된 요청 | \(.loadgen.dropped | n) (1건 이상이면 무효) |",
    "| 로그인 p50 / p99 (ms) | \(.loadgen.login_p50_ms | n) / \(.loadgen.login_p99_ms | n) |",
    "| 로그인하지 못한 사용자 | \(.loadgen.login_failed | n) (1명 이상이면 무효) |",
    "| 가상 사용자 최대 수 | \(.loadgen.vus_max | n) |",
    "| 부하 발생기의 메모리 최댓값 (GB) | \(.loadgen.k6_mem_max_gb | n) |",
    "",
    "## 정합성 검증",
    "",
    (if .verify == null then "정합성 검증 결과가 없다. 검증을 실행하지 못했다." else
      "| 항목 | 값 |", "|---|---|",
      "| DB의 확정 예약 수 | \(.verify.confirmed_total) |",
      "| 번복된 예약 수 | \(.verify.revoked_total) |",
      (if .verify.client == null then "| 응답 기록 대조 | 하지 않음(예약 흐름이 꺼져 있다) |" else
        "| 기록된 응답 수 | \(.verify.client.requests) |",
        "| 기록에 등장한 사용자 | \(.verify.client.users) |",
        "| 확정을 가진 사용자(기록 기준) | \(.verify.client.users_confirmed) |",
        "| 결과를 모르는 (사용자, 반) | \(.verify.client.uncertain_pairs) |"
      end),
      "| 위반 | \(.violations)건 |",
      (if .violations > 0 then "", "### 위반 목록 (처음 50건)", "",
        (.verify.violations[:50][] | "- `\(.check)` (단지 \(.complex_id)): \(.detail)") else empty end)
    end),
    "",
    "## 관찰",
    "",
    "(사람이 적는다)"
  ' "$run_json"
  echo
  echo "## 가상 데이터 설정"
  echo
  if [ -s "$scenario" ]; then
    echo '```toml'
    cat "$scenario"
    echo '```'
  else
    echo "설정 파일을 찾을 수 없다: $scenario"
  fi
} > "$out"

verdict=$(jq -r 'if .valid and .violations == 0 then "유효, 정합성 통과" else "실패: " + ((.invalid_reasons + (if .violations == null then [] elif .violations > 0 then ["정합성 위반 \(.violations)건"] else [] end)) | join(", ")) end' "$run_json")
echo "보고서: ${out#/workspace/} ($verdict)"
jq -e '.valid and .violations == 0' "$run_json" > /dev/null
