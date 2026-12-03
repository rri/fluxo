#!/bin/sh
# Visual record of every page and state (docs/ui.md §2), for comparing two builds.
#
#   ./visual.sh seed  BIN            seed a fresh instance through its own forms → out/seed
#   ./visual.sh shoot BIN NAME [RE]  screenshot a fresh copy of out/seed with BIN → out/NAME
#   ./visual.sh diff  A B [RE]       compare out/A with out/B → out/diff-A-B (report.txt, red = changed)
#   ./visual.sh side  A B FILE [Y0 Y1]  A beside B for one screenshot → out/side
#   ./visual.sh readme BIN           seed a small, realistic plan and shoot the README's screenshots
#                                     → docs/screenshots
#
# RE limits shots to names matching it, e.g. '__desk-light'. Repeat runs differ by under 0.6% (times).
set -e
V=$(cd "$(dirname "$0")" && pwd); O=$V/out; mkdir -p "$O"
serve() { # BIN DATA PORT
  P=$(ss -ltnpH "sport = :$3" | grep -o 'pid=[0-9]*' | cut -d= -f2 || true); [ -n "$P" ] && kill $P && sleep 0.7
  FLUXO_DATA_DIR=$2 FLUXO_LISTEN=127.0.0.1:$3 FLUXO_SETUP_TOKEN=visual FLUXO_SECURE_COOKIES=false RUST_LOG=warn \
    nohup "$1" > "$2.log" 2>&1 & echo $! > "$2.pid"
  for i in 1 2 3 4 5 6 7 8 9 10; do curl -sf "http://127.0.0.1:$3/api/health" > /dev/null && return; sleep 0.5; done
  echo "fluxo didn't start: see $2.log"; exit 1
}
case $1 in
  seed)  rm -rf "$O/seed" && mkdir "$O/seed" && serve "$(realpath "$2")" "$O/seed" 18310
         BASE=http://127.0.0.1:18310 DATA=$O/seed node "$V/seed.mjs"; kill "$(cat "$O/seed.pid")" ;;
  shoot) D=$O/data-$3; rm -rf "$D" "$O/$3" && cp -r "$O/seed" "$D" && serve "$(realpath "$2")" "$D" 18311
         BASE=http://127.0.0.1:18311 SEED=$D/seed.json OUT=$O/$3 ONLY=$4 node "$V/capture.mjs"; kill "$(cat "$D.pid")" ;;
  diff)  A=$O/$2 B=$O/$3 DIFF=$O/diff-$2-$3 ONLY=$4 node "$V/compare.mjs" ;;
  readme) rm -rf "$O/readme" && mkdir "$O/readme" && serve "$(realpath "$2")" "$O/readme" 18312
         BASE=http://127.0.0.1:18312 OUT=$V/../../../docs/screenshots node "$V/readme.mjs"; kill "$(cat "$O/readme.pid")" ;;
  side)  A=$O/$2 B=$O/$3 OUT=$O/side node "$V/sbs.mjs" "$4" ${5:-0} ${6:-99999} ;;
  *)     sed -n 2,13p "$0"; exit 1 ;;
esac
