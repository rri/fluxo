#!/usr/bin/env bash
# fluxo's security suite: builds fluxo, starts a throwaway instance on a free local port with its own
# data directory, runs security.py against it (about two minutes), and stops it.
#
#   ./tests/security/run.sh            # exit status 1 if any check fails
#
# Needs python3 with requests. Results: target/security/results.json; server log beside it.
set -euo pipefail
cd "$(dirname "$0")/../.."

python3 -c 'import requests' 2>/dev/null || { echo "Needs python3 with requests (pip install requests)." >&2; exit 2; }
cargo build --quiet --bin fluxo

dir=target/security
rm -rf "$dir" && mkdir -p "$dir/data"
port=$(python3 -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])')
base="http://127.0.0.1:$port"
setup=$(python3 -c 'import secrets; print(secrets.token_urlsafe(24))')

FLUXO_DATA_DIR="$dir/data" FLUXO_LISTEN="127.0.0.1:$port" FLUXO_PUBLIC_URL="$base" \
  FLUXO_SECURE_COOKIES=false FLUXO_SETUP_TOKEN="$setup" \
  ./target/debug/fluxo serve > "$dir/server.log" 2>&1 &
pid=$!
trap 'kill $pid 2>/dev/null || true' EXIT

for _ in $(seq 1 100); do
  curl -sf "$base/api/health" > /dev/null && break
  kill -0 $pid 2>/dev/null || { echo "fluxo didn't start:" >&2; cat "$dir/server.log" >&2; exit 2; }
  sleep 0.1
done

python3 -I tests/security/security.py "$base" "$setup" "$dir/results.json"
