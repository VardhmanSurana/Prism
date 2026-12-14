#!/usr/bin/env bash
# Stop the Prism web dev servers (backend on 8269 and Vite on 3005).
set -u
for port in 8269 3005; do
  pids=$(fuser "$port/tcp" 2>/dev/null | tr -s ' ' '\n' | grep -E '^[0-9]+$' || true)
  if [ -n "$pids" ]; then
    echo "[stop-web] Killing processes on port $port: $pids"
    kill $pids 2>/dev/null || true
  else
    echo "[stop-web] Nothing listening on port $port"
  fi
done
# Also clean up any lingering backend/vite processes by name
pkill -f "prism-backend-rust" 2>/dev/null || true
pkill -f "vite" 2>/dev/null || true
echo "[stop-web] Done."
