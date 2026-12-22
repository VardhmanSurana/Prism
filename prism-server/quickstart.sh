#!/usr/bin/env bash
# Prism Server — one-command setup for someone who just wants it running.
#
# This script exists so "instant setup" is actually instant for the Docker
# path: no .env editing, no docker-compose flags to remember, no grepping
# logs for the setup code. Run it, wait, get a URL and a code.
#
#   curl -fsSL https://raw.githubusercontent.com/VardhmanSurana/Prism/main/prism-server/quickstart.sh | bash
#
# or, from a clone:
#
#   cd prism-server && ./quickstart.sh
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")"

if ! command -v docker >/dev/null 2>&1; then
  echo "Docker isn't installed. Get it from https://docs.docker.com/get-docker/ and run this again." >&2
  exit 1
fi

if ! docker compose version >/dev/null 2>&1; then
  echo "Docker Compose isn't available. Docker Desktop includes it; on Linux, install the compose plugin." >&2
  exit 1
fi

if [ ! -f .env ]; then
  cp .env.example .env
  echo "Created .env (nothing in it is required — Prism generates its own setup code and keys)."
fi

echo "Starting Prism Server..."
docker compose up -d

PORT="$(grep -E '^PRISM_PORT=' .env | cut -d= -f2)"
PORT="${PORT:-8269}"

echo -n "Waiting for Prism to come up"
for _ in $(seq 1 60); do
  if curl -fsS "http://localhost:${PORT}/health" >/dev/null 2>&1; then
    echo " — ready."
    break
  fi
  echo -n "."
  sleep 1
done

echo ""
echo "Open:        http://localhost:${PORT}"
IP="$(hostname -I 2>/dev/null | awk '{print $1}')"
if [ -n "${IP:-}" ]; then
  echo "From another device on your network: http://${IP}:${PORT}"
fi

CODE="$(docker compose exec -T prism-server cat /data/db/setup-code.txt 2>/dev/null || true)"
if [ -n "$CODE" ]; then
  echo "Setup code:  $CODE   (only needed if you open Prism from a device other than this one — a browser on this machine claims the library without it)"
fi

echo ""
echo "Everything Prism stores (database, photos, thumbnails) lives in Docker volumes and survives"
echo "'docker compose down'. To upgrade later: docker compose pull && docker compose up -d"
