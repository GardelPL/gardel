#!/bin/bash
# Milliseconds per `JSON.parse` of a document just under gjson's 4 MiB limit, for each kind
# of document. Build first, in this directory:
#
#   gardelc --project . --strict
#
# Each kind runs with 0 rounds (building the document only) and with ROUNDS rounds, RUNS
# times each; a parse costs the difference of the medians, divided by ROUNDS.
# usage: run.sh [ROUNDS] [RUNS]
cd "$(dirname "$0")"
ROUNDS=${1:-10}
RUNS=${2:-5}
BIN=./build/gjson_parse_bench_bin
[ -x "$BIN" ] || BIN=$BIN.exe
[ -x "$BIN" ] || { echo "no $BIN: build with gardelc --project . --strict"; exit 2; }

median() { sort -n | awk '{a[NR]=$1} END {print a[int((NR+1)/2)]}'; }
ms() { # kind rounds: milliseconds of one run
  local s e
  s=$(date +%s%N)
  "$BIN" "$1" "$2" > /dev/null || { echo "$1 $2 failed" >&2; exit 1; }
  e=$(date +%s%N)
  echo $(( (e - s) / 1000000 ))
}

for kind in items chars escapes records; do
  base=$(for _ in $(seq "$RUNS"); do ms "$kind" 0; done | median)
  full=$(for _ in $(seq "$RUNS"); do ms "$kind" "$ROUNDS"; done | median)
  info=$("$BIN" "$kind" 1)
  awk -v k="$kind" -v b="$base" -v f="$full" -v r="$ROUNDS" -v i="$info" \
    'BEGIN {printf "%-8s %7.1f ms per parse   (build %d ms; %s)\n", k, (f - b) / r, b, i}'
done
