#!/usr/bin/env bash
# 여러 측정의 수치를 한 표로 묶는다(중앙값, 최솟값, 최댓값). dev 컨테이너 안에서 실행한다.
# 사용법: summary.sh <phase> <출력 이름> <측정 이름>...
# 입력: <RUN_DIR>/runs/<측정 이름>.json (measure-report.sh가 만든다)
# 출력: <phase>/notes/reports/<출력 이름>.md
# 무효이거나 정합성이 깨진 실행은 표에서 빼고 따로 적는다.
set -euo pipefail

phase="${1:?phase가 필요하다}"
out_name="${2:?출력 이름이 필요하다}"
shift 2
if [ "$#" -eq 0 ]; then
  echo "측정 이름이 하나 이상 필요하다" >&2
  exit 1
fi
root="/workspace/$phase"
run_dir="${RUN_DIR:-$root/out}"
report_dir="${REPORT_DIR:-$root/notes/reports}"
out="$report_dir/$out_name.md"
mkdir -p "$report_dir"

files=()
for name in "$@"; do
  file="$run_dir/runs/$name.json"
  if [ ! -s "$file" ]; then
    echo "측정 결과가 없다: $file (make measure NAME=$name 을 먼저 실행한다)" >&2
    exit 1
  fi
  files+=("$file")
done

jq -rs --arg title "$out_name" '
  def n: if . == null then "없음" elif (. | type) == "number" then (. * 100 | round / 100 | tostring) else tostring end;
  def median: map(select(. != null)) | sort | if length == 0 then null elif length % 2 == 1 then .[length / 2 | floor] else (.[length / 2 - 1] + .[length / 2]) / 2 end;
  def lo: map(select(. != null)) | min;
  def hi: map(select(. != null)) | max;
  . as $all |
  [$all[] | select(.valid and .violations == 0)] as $good |
  [$all[] | select((.valid and .violations == 0) | not)] as $bad |
  "# 측정 요약 — \($title)",
  "",
  "유효한 실행 \($good | length)번 / 전체 \($all | length)번. 무효이거나 정합성이 깨진 실행은 표에 넣지 않는다.",
  "",
  (if ($bad | length) > 0 then
    "## 표에서 뺀 실행", "",
    ($bad[] | "- `\(.name)`: \((.invalid_reasons + (if .violations == null then [] elif .violations > 0 then ["정합성 위반 \(.violations)건"] else [] end)) | join(", "))"),
    ""
  else empty end),
  (if ($good | length) == 0 then "유효한 실행이 없다." else
    "## 수치", "",
    "| 지표 | \($good | map(.name) | join(" | ")) | 중앙값 | 최소 | 최대 |",
    "|---|\($good | map("---") | join("|"))|---|---|---|",
    ($good[0].metrics | keys_unsorted[] as $k |
      [$good[] | .metrics[$k]] as $vals |
      "| \($k) | \($vals | map(n) | join(" | ")) | **\($vals | median | n)** | \($vals | lo | n) | \($vals | hi | n) |"),
    "",
    "## 실행 조건", "",
    "| 실행 | 시각 (UTC) | 커밋 | 구성 | DB 데이터 위치 | 접속자 | 초깃값 |",
    "|---|---|---|---|---|---|---|",
    ($good[] | "| `\(.name)` | \(.at_utc) | \(.commit) | \(.config_label) | \(.env.data_kind) | \(.meta.config.users) | \(.meta.config.seed) |"),
    "",
    "같은 장비의 Docker에서 잰 수치는 구성 간 비교용이며, 운영 성능의 추정치가 아니다."
  end)
' "${files[@]}" > "$out"

echo "요약: $phase/notes/reports/$out_name.md"
