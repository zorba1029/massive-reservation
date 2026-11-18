#!/usr/bin/env bash
# 예약의 전체 흐름을 실제 API로 확인한다. dev 컨테이너 안에서 실행한다.
# 로그인 → 회차·반 조회 → 예약 → 같은 키 재요청 → 중복 → 내 예약 → 취소 → 다시 취소 → 내 예약
set -euo pipefail

BASE="${BASE_URL:-http://api:8080}"
LOGIN="${E2E_LOGIN:-c1_u2}"
PASSWORD="${E2E_PASSWORD:-test-password}"
BODY=$(mktemp)
trap 'rm -f "$BODY"' EXIT

fail() {
  echo "e2e 실패: $1" >&2
  echo "응답: $(cat "$BODY")" >&2
  exit 1
}

# call <메서드> <경로> [멱등 키] [본문] → HTTP 상태 코드를 출력하고 본문은 $BODY에 둔다.
call() {
  local method="$1" path="$2" key="${3:-}" data="${4:-}"
  local args=(-s -o "$BODY" -w '%{http_code}' -X "$method" "$BASE$path" -H 'X-Traffic-Kind: reserve')
  [ -n "${TOKEN:-}" ] && args+=(-H "Authorization: Bearer $TOKEN")
  [ -n "$key" ] && args+=(-H "Idempotency-Key: $key")
  [ -n "$data" ] && args+=(-H 'Content-Type: application/json' -d "$data")
  curl "${args[@]}"
}

# expect <설명> <기대 상태> <실제 상태> [jq 식] [기대 값]
expect() {
  local what="$1" want="$2" got="$3" expr="${4:-}" value="${5:-}"
  [ "$got" = "$want" ] || fail "$what: HTTP $want를 기대했지만 $got"
  if [ -n "$expr" ]; then
    local actual
    actual=$(jq -r "$expr" "$BODY")
    [ "$actual" = "$value" ] || fail "$what: $expr = $value를 기대했지만 $actual"
  fi
  echo "  통과: $what"
}

RUN="e2e-$(date +%s)-$$"

status=$(call POST /api/v1/auth/login "" "{\"login\":\"$LOGIN\",\"password\":\"$PASSWORD\"}")
expect "로그인" 200 "$status"
TOKEN=$(jq -r .token "$BODY")

status=$(call GET /api/v1/rounds/current)
expect "현재 회차" 200 "$status"
ROUND=$(jq -r .round_id "$BODY")

status=$(call GET "/api/v1/rounds/$ROUND/classes")
expect "반 목록" 200 "$status"
CLASS=$(jq -r '.classes[0].class_id' "$BODY")
[ "$CLASS" != "null" ] || fail "반이 하나도 없다"

status=$(call GET "/api/v1/rounds/$ROUND/availability")
expect "잔여석" 200 "$status"
BEFORE=$(jq -r ".classes[] | select(.class_id == $CLASS) | .remaining" "$BODY")

status=$(call POST "/api/v1/rounds/$ROUND/classes/$CLASS/reservations" "$RUN-r1")
expect "예약" 201 "$status" .code CONFIRMED
RESERVATION=$(jq -r .reservation_id "$BODY")

status=$(call POST "/api/v1/rounds/$ROUND/classes/$CLASS/reservations" "$RUN-r1")
expect "같은 키로 재요청하면 같은 예약" 200 "$status" .reservation_id "$RESERVATION"

status=$(call POST "/api/v1/rounds/$ROUND/classes/$CLASS/reservations" "$RUN-r2")
expect "다른 키로 같은 반은 중복" 409 "$status" .code DUPLICATE

status=$(call GET "/api/v1/rounds/$ROUND/availability")
expect "예약 뒤 잔여석이 하나 줄었다" 200 "$status" ".classes[] | select(.class_id == $CLASS) | .remaining" "$((BEFORE - 1))"

status=$(call GET /api/v1/me/reservations)
expect "내 예약에 1건" 200 "$status" '.reservations | length' 1

status=$(call DELETE "/api/v1/reservations/$RESERVATION" "$RUN-c1")
expect "취소" 200 "$status" .code CANCELLED

status=$(call DELETE "/api/v1/reservations/$RESERVATION" "$RUN-c2")
expect "다시 취소해도 같은 응답" 200 "$status" .code CANCELLED

status=$(call GET /api/v1/me/reservations)
expect "내 예약이 비었다" 200 "$status" '.reservations | length' 0

status=$(call GET "/api/v1/rounds/$ROUND/availability")
expect "취소 뒤 잔여석이 돌아왔다" 200 "$status" ".classes[] | select(.class_id == $CLASS) | .remaining" "$BEFORE"

echo "e2e 통과"
