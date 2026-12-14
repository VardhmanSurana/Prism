#!/usr/bin/env bash

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
BACKEND_LOG="$ROOT/backend_rust/backend.log"

# Cleanup: kill frontend, backend, and log streamer
cleanup() {
  echo ""
  echo "[web] Shutting down Vite web server and backend..."
  [ -n "$VITE_PID" ] && kill "$VITE_PID" 2>/dev/null || true
  [ -n "$LOG_PID" ] && kill "$LOG_PID" 2>/dev/null || true
  if [ -f "$ROOT/backend_rust/backend.pid" ]; then
    kill "$(cat "$ROOT/backend_rust/backend.pid")" 2>/dev/null || true
    rm -f "$ROOT/backend_rust/backend.pid"
  fi
}
trap cleanup EXIT INT TERM

# ── Check if Backend is already running ─────────────────────────────────────
BACKEND_PORT=8269
FRONTEND_PORT=3005

# `lsof` is not installed on all systems; fall back to ss (works even for
# suspended processes, whose sockets stay bound).
find_port_pids() {
  if command -v lsof >/dev/null 2>&1; then
    lsof -ti ":$1"
  elif command -v ss >/dev/null 2>&1; then
    ss -tlnp 2>/dev/null | grep ":$1 " | grep -oE 'pid=[0-9]+' | cut -d= -f2 | sort -u
  fi
}

if find_port_pids $BACKEND_PORT | grep -q . ; then
    echo "[web] Backend is already running on port $BACKEND_PORT."
    echo "[web] Killing existing backend on port $BACKEND_PORT for clean restart..."
    # SIGKILL, not SIGTERM: a suspended (SIGSTOP'd) process never runs its
    # signal handlers, so a polite kill leaves the port bound forever.
    find_port_pids $BACKEND_PORT | xargs -r kill -9 2>/dev/null || true
    find_port_pids $FRONTEND_PORT | xargs -r kill -9 2>/dev/null || true
    sleep 1
fi

echo "[web] Starting Rust Backend on port $BACKEND_PORT..."
touch "$BACKEND_LOG"
(
  cd "$ROOT/backend_rust"
  export PORT=$BACKEND_PORT
  nohup cargo run > "$BACKEND_LOG" 2>&1 &
  echo $! > "$ROOT/backend_rust/backend.pid"
  echo "[web] Rust Backend started (PID $(cat "$ROOT/backend_rust/backend.pid"))"
)

# ── Wait for backend to be ready ─────────────────────────────────────────────
echo "[web] Waiting for backend on port $BACKEND_PORT..."
for i in $(seq 1 300); do
  if curl -s --max-time 2 -o /dev/null -w '' "http://127.0.0.1:$BACKEND_PORT/api/v1/photos/stats" 2>/dev/null; then
    echo "[web] Backend is ready."
    break
  fi
  sleep 0.1
done

# ── Stream Backend Logs ──────────────────────────────────────────────────────
tail -f "$BACKEND_LOG" &
LOG_PID=$!

# ── Frontend (Vite web server only, no Tauri) ─────────────────────────────────
(
  cd "$ROOT/frontend"
  exec pnpm run dev
) &

VITE_PID=$!
echo "[web] Vite web server started (PID $VITE_PID)"

wait $VITE_PID 2>/dev/null || true
