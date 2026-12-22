#!/usr/bin/env bash
# Prism Server — one-command setup for someone who just wants it running.
#
# This script exists so "instant setup" is actually instant for the Docker
# path: no manual .env editing required, no docker-compose flags to
# remember, no grepping logs for the setup code. Run it, wait, get a URL
# and a code.
#
#   curl -fsSL https://raw.githubusercontent.com/VardhmanSurana/Prism/main/prism-server/quickstart.sh | bash
#
# or, from a clone:
#
#   cd prism-server && ./quickstart.sh
#
# Every setting below is optional. Press Enter at any prompt to skip it and
# keep the safe default — that's the whole non-technical path: hit Enter
# until it starts. Type a value instead if you want to set it.
#
# Running non-interactively (piped into bash, a CI job, or a script/agent
# calling this directly) skips every question automatically and just uses
# the defaults — this script never blocks waiting for input it can't get.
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

INTERACTIVE=0
if [ -t 0 ] && [ -t 1 ]; then
  INTERACTIVE=1
fi

# Replaces (or adds) KEY=value in .env without touching anything else in
# the file, and without the sed-metacharacter-escaping problems a password
# or token value could trigger.
set_env_var() {
  local key="$1" value="$2"
  touch .env
  grep -v "^${key}=" .env > .env.tmp 2>/dev/null || true
  mv .env.tmp .env
  printf '%s=%s\n' "$key" "$value" >> .env
}

# One prompt per setting: Enter skips it (default stays), typing a value
# configures it. $4 = "secret" hides what you type (for passwords/tokens).
prompt_var() {
  local key="$1" default_desc="$2" question="$3" secret="${4:-}"
  local value=""
  if [ "$secret" = "secret" ]; then
    read -r -s -p "$question [Enter to skip, default: ${default_desc}]: " value
    echo ""
  else
    read -r -p "$question [Enter to skip, default: ${default_desc}]: " value
  fi
  if [ -n "$value" ]; then
    set_env_var "$key" "$value"
  fi
}

FIRST_RUN=0
if [ ! -f .env ]; then
  cp .env.example .env
  FIRST_RUN=1
  echo "Created .env (nothing in it is required — Prism generates its own setup code and keys)."
fi

if [ "$FIRST_RUN" = "1" ] && [ "$INTERACTIVE" = "1" ]; then
  echo ""
  read -r -p "Want to configure any settings now? Press Enter to skip all of them and use the safe defaults, or type 'y' to go through them one at a time: " REVIEW
  if [ "$REVIEW" = "y" ] || [ "$REVIEW" = "Y" ]; then
    echo ""
    echo "For each one: press Enter to skip it (keep the default), or type a value."
    echo ""
    prompt_var "PRISM_PORT" "8269" "Which port should Prism use on this machine?"
    prompt_var "PRISM_SETUP_TOKEN" "auto-generated, shown after startup" "Set your own setup code (8+ characters) instead of a random one?"
    prompt_var "PRISM_ADMIN_USERNAME" "none — claim the account in the browser instead" "Create the administrator account on boot — username?"
    prompt_var "PRISM_ADMIN_PASSWORD" "none" "Administrator password (only used if you set a username above)" secret
    prompt_var "API_KEY" "none — not required for the web UI" "An API key for scripts/integrations?"
    prompt_var "GPU_MODE" "cpu" "GPU acceleration? Type 'cuda' for an NVIDIA GPU (needs nvidia-container-toolkit), or skip for CPU-only"
    prompt_var "RUST_LOG" "info" "Log verbosity (error/warn/info/debug/trace)?"
    echo ""
  fi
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
echo "To change a setting later without re-running this script: edit .env, then docker compose up -d."
