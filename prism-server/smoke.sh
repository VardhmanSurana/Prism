#!/usr/bin/env bash
# End-to-end smoke test for the Docker one-command flow.
#
# Starts a fresh compose project (own volumes and port), waits for /health,
# checks that /auth/status says needs_setup, claims the admin with the
# generated setup code, and asserts 201. Cleans up afterwards.
set -euo pipefail

cd "$(dirname "$0")"
export PRISM_PORT="${PRISM_PORT:-18269}"
PROJECT="${PRISM_SMOKE_PROJECT:-prism-smoke-$$}"
COMPOSE=(docker compose -p "$PROJECT")

cleanup() {
  "${COMPOSE[@]}" down -v --remove-orphans >/dev/null 2>&1 || true
}
trap cleanup EXIT

echo "[smoke] starting compose project $PROJECT on port $PRISM_PORT"
"${COMPOSE[@]}" up -d --build

BASE="http://127.0.0.1:${PRISM_PORT}"
READY=0
for _ in $(seq 1 90); do
  if curl -fsS "$BASE/health" >/dev/null 2>&1; then
    READY=1
    break
  fi
  sleep 2
done
if [ "$READY" != "1" ]; then
  echo "[smoke] server never became healthy; last logs:" >&2
  "${COMPOSE[@]}" logs --tail=80 >&2 || true
  exit 1
fi
echo "[smoke] health: $(curl -fsS "$BASE/health")"

STATUS="$(curl -fsS "$BASE/api/v1/auth/status")"
echo "[smoke] status: $STATUS"
echo "$STATUS" | grep -q '"needs_setup":true' || {
  echo "[smoke] expected needs_setup=true on a fresh volume" >&2
  exit 1
}

CODE="$("${COMPOSE[@]}" logs 2>&1 | grep -o 'setup code: [A-Z0-9-]*' | tail -1 | sed 's/setup code: //' || true)"
if [ -z "$CODE" ]; then
  CODE="$("${COMPOSE[@]}" exec -T prism-server cat /data/db/setup-code.txt 2>/dev/null | tr -d '\r\n' || true)"
fi
if [ -z "$CODE" ]; then
  echo "[smoke] could not find the generated setup code" >&2
  exit 1
fi
echo "[smoke] found setup code ($CODE)"

BODY="$(mktemp)"
trap 'rm -f "$BODY"; cleanup' EXIT
HTTP_CODE="$(curl -sS -o "$BODY" -w '%{http_code}' -X POST "$BASE/api/v1/auth/setup" \
  -H 'Content-Type: application/json' \
  -d "{\"username\":\"smoke-admin\",\"password\":\"a long smoke password\",\"setup_token\":\"$CODE\"}")"
if [ "$HTTP_CODE" != "201" ]; then
  echo "[smoke] setup claim returned $HTTP_CODE: $(cat "$BODY")" >&2
  exit 1
fi
echo "[smoke] claim returned 201 — OK"

AFTER="$(curl -fsS "$BASE/api/v1/auth/status")"
echo "$AFTER" | grep -q '"needs_setup":false' || {
  echo "[smoke] expected needs_setup=false after the claim" >&2
  exit 1
}
echo "[smoke] passed"
