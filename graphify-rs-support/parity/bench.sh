#!/usr/bin/env bash
# Gate 3 performance benchmark for graphify-rs (locked definition in 00-parity-matrix.md).
#
# Usage:
#   bench.sh --corpus DIR --python-graphify EXE [--candidate-bin EXE] [--runs 5]
#            [--touch-file REL] [--out DIR] [--python-mode update|extract-no-cluster]
#            [--candidate-full "CMD"] [--candidate-incr "CMD"]
#
# Measures, for Python Graphify and optionally for graphify-rs:
#   * full build: graphify-out/ removed before every run (empty cache)
#   * 1-file update: warm cache (one build first), then the touched file alternates between
#     its original content and the same small edit, so every measured run changes content.
# Reports median and p95 of wall time, and the maximum max-RSS over the runs, per mode.
# Works on Linux (GNU /usr/bin/time -v) and macOS (BSD /usr/bin/time -l).
#
# The corpus is never modified: every implementation runs on its own copy under --out.
# {corpus} in a candidate command is replaced by that copy's path. The candidate command
# must write <copy>/graphify-out/graph.json. Default candidate commands:
#   full: "<bin> extract <copy>"   incr: "<bin> update <copy>"
#
# Extract vs resolve: Python "graphify update" has no --timing; "graphify extract --timing"
# prints "[graphify timing] AST extract" which INCLUDES cross-file resolution. With
# --python-mode extract-no-cluster the script also runs extract --code-only --no-cluster
# --timing and records those stage times (note: --code-only skips docs, so its graph differs
# from the update graph). If the candidate prints "[graphify-rs timing] extract: Ns" and
# "resolve: Ns" lines on stderr they are recorded too; otherwise reported as not obtainable.
set -u

CORPUS=""; PYGFY=""; CAND=""; RUNS=5; TOUCH="crates/sandbox/src/credentials/secrets.rs"
OUT=""; PYMODE="update"; CAND_FULL=""; CAND_INCR=""
while [ $# -gt 0 ]; do
  case "$1" in
    --corpus) CORPUS="$2"; shift 2;;
    --python-graphify) PYGFY="$2"; shift 2;;
    --candidate-bin) CAND="$2"; shift 2;;
    --candidate-full) CAND_FULL="$2"; shift 2;;
    --candidate-incr) CAND_INCR="$2"; shift 2;;
    --runs) RUNS="$2"; shift 2;;
    --touch-file) TOUCH="$2"; shift 2;;
    --out) OUT="$2"; shift 2;;
    --python-mode) PYMODE="$2"; shift 2;;
    -h|--help) sed -n 2,26p "$0"; exit 0;;
    *) echo "unknown arg: $1" >&2; exit 2;;
  esac
done
[ -n "$CORPUS" ] && [ -d "$CORPUS" ] || { echo "--corpus DIR required" >&2; exit 2; }
[ -n "$PYGFY" ] || { echo "--python-graphify EXE required" >&2; exit 2; }
[ "$RUNS" -ge 5 ] || echo "warning: Gate 3 requires >= 5 runs (got $RUNS)" >&2
CORPUS=$(cd "$CORPUS" && pwd)
[ -n "$OUT" ] || OUT=$(mktemp -d "${TMPDIR:-/tmp}/graphify-bench.XXXXXX")
mkdir -p "$OUT"; OUT=$(cd "$OUT" && pwd)

TIME_BIN=/usr/bin/time
if [ ! -x "$TIME_BIN" ]; then echo "/usr/bin/time not found" >&2; exit 2; fi
if "$TIME_BIN" -v true >/dev/null 2>&1; then TIME_KIND=gnu; else TIME_KIND=bsd; fi

# run_timed CMD... : prints "wall_seconds rss_kb exit_code"
run_timed() {
  local tf; tf=$(mktemp "${TMPDIR:-/tmp}/benchtime.XXXXXX")
  local rc=0
  if [ "$TIME_KIND" = gnu ]; then
    "$TIME_BIN" -v -o "$tf" "$@" >/dev/null 2>>"$OUT/stderr.log" || rc=$?
    local wall rss
    wall=$(awk -F': ' '/Elapsed \(wall clock\)/ {print $2}' "$tf")
    rss=$(awk -F': ' '/Maximum resident set size/ {print $2}' "$tf")
    wall=$(awk -v t="$wall" 'BEGIN{n=split(t,a,":"); s=0; for(i=1;i<=n;i++) s=s*60+a[i]; printf "%.3f", s}')
  else
    "$TIME_BIN" -l -o "$tf" "$@" >/dev/null 2>>"$OUT/stderr.log" || rc=$?
    local wall rss
    wall=$(awk '/ real/ {print $1}' "$tf" | head -1)
    rss=$(awk '/maximum resident set size/ {print $1}' "$tf" | head -1)
    rss=$(( ${rss:-0} / 1024 ))
  fi
  rm -f "$tf"
  echo "$wall $rss $rc"
}

copy_corpus() { # src dst
  rm -rf "$2"; mkdir -p "$2"
  (cd "$1" && tar -cf - --exclude=./graphify-out --exclude=./target .) | (cd "$2" && tar -xf -)
}

apply_edit() { # file variant(0=original,1=edited)
  if [ "$2" = 1 ]; then
    cp "$1" "$1.bench-orig"
    printf '\n// graphify-rs bench edit\n' >> "$1"
  else
    [ -f "$1.bench-orig" ] && cp "$1.bench-orig" "$1"
  fi
}

stats() { # file with "wall rss rc" lines -> "median p95 maxrss failures"
  python3 - "$1" <<'PY'
import sys, math
rows = [l.split() for l in open(sys.argv[1]) if l.strip()]
w = sorted(float(r[0]) for r in rows)
rss = [int(float(r[1])) for r in rows]
fail = sum(1 for r in rows if r[2] != "0")
def pct(p):
    if not w: return float("nan")
    k = (len(w) - 1) * p
    f = math.floor(k); c = min(f + 1, len(w) - 1)
    return w[f] + (w[c] - w[f]) * (k - f)
med = pct(0.5); p95 = pct(0.95)
print(f"{med:.3f} {p95:.3f} {max(rss) if rss else 0} {fail}")
PY
}

bench_impl() { # name full_cmd_template incr_cmd_template
  local name="$1" full="$2" incr="$3"
  local work="$OUT/work-$name"
  copy_corpus "$CORPUS" "$work"
  local fcmd icmd
  fcmd=${full//\{corpus\}/$work}
  icmd=${incr//\{corpus\}/$work}
  : > "$OUT/$name.full.runs"
  local i
  for i in $(seq 1 "$RUNS"); do
    rm -rf "$work/graphify-out"
    (cd "$work" && run_timed bash -c "$fcmd") >> "$OUT/$name.full.runs"
  done
  # warm cache for incremental runs
  rm -rf "$work/graphify-out"
  (cd "$work" && run_timed bash -c "$fcmd") > "$OUT/$name.warmup"
  : > "$OUT/$name.incr.runs"
  local target="$work/$TOUCH"
  if [ ! -f "$target" ]; then echo "touch file missing: $TOUCH" >&2; return 1; fi
  cp "$target" "$target.bench-orig"
  for i in $(seq 1 "$RUNS"); do
    if [ $((i % 2)) = 1 ]; then apply_edit "$target" 1; else apply_edit "$target" 0; fi
    (cd "$work" && run_timed bash -c "$icmd") >> "$OUT/$name.incr.runs"
  done
  cp "$target.bench-orig" "$target"; rm -f "$target.bench-orig"
  local nodes
  nodes=$(python3 -c "import json,sys; g=json.load(open(sys.argv[1])); print(len(g['nodes']), len(g.get('links', g.get('edges', []))))" "$work/graphify-out/graph.json" 2>/dev/null || echo "n/a n/a")
  echo "$name|$nodes" > "$OUT/$name.graph"
}

PY_FULL="\"$PYGFY\" update \"{corpus}\""
PY_INCR="\"$PYGFY\" update \"{corpus}\""
if [ "$PYMODE" = extract-no-cluster ]; then
  PY_FULL="\"$PYGFY\" extract \"{corpus}\" --code-only --no-cluster --timing 2>>\"$OUT/python.timing.log\""
  PY_INCR="$PY_FULL"
fi
: > "$OUT/stderr.log"
bench_impl python "$PY_FULL" "$PY_INCR"

HAVE_CAND=0
if [ -n "$CAND" ] || [ -n "$CAND_FULL" ]; then
  HAVE_CAND=1
  [ -n "$CAND_FULL" ] || CAND_FULL="\"$CAND\" extract \"{corpus}\" 2>>\"$OUT/candidate.timing.log\""
  [ -n "$CAND_INCR" ] || CAND_INCR="\"$CAND\" update \"{corpus}\" 2>>\"$OUT/candidate.timing.log\""
  bench_impl candidate "$CAND_FULL" "$CAND_INCR"
fi

{
  echo "# Gate 3 benchmark"
  echo
  echo "- corpus: $CORPUS"
  echo "- runs per measurement: $RUNS; time tool: $TIME_KIND /usr/bin/time; python mode: $PYMODE"
  echo "- touched file: $TOUCH"
  echo "- host: $(uname -srm); cores: $( (command -v nproc >/dev/null && nproc) || sysctl -n hw.ncpu)"
  echo
  echo "| impl | mode | median wall s | p95 wall s | max RSS MiB | failed runs | nodes / links |"
  echo "|---|---|---:|---:|---:|---:|---|"
  for name in python candidate; do
    [ "$name" = candidate ] && [ "$HAVE_CAND" = 0 ] && continue
    g=$(cut -d'|' -f2 "$OUT/$name.graph" 2>/dev/null)
    for mode in full incr; do
      read -r med p95 rss fail <<<"$(stats "$OUT/$name.$mode.runs")"
      rss_mib=$(awk -v r="$rss" 'BEGIN{printf "%.1f", r/1024}')
      label=$mode; [ $mode = incr ] && label="1-file update"
      echo "| $name | $label | $med | $p95 | $rss_mib | $fail | $g |"
    done
  done
  echo
  echo "Raw runs (wall_s rss_kb exit):"
  for f in "$OUT"/*.runs; do echo "- $(basename "$f"): $(tr '\n' ';' < "$f")"; done
  if [ -f "$OUT/python.timing.log" ]; then
    echo; echo "Python stage timings (--timing, AST extract includes resolution):"
    grep "graphify timing" "$OUT/python.timing.log" | sed 's/^/    /'
  else
    echo; echo "Extract vs resolve (Python): not obtainable from 'graphify update' (no --timing); rerun with --python-mode extract-no-cluster for stage timings."
  fi
  if [ -f "$OUT/candidate.timing.log" ] && grep -q "timing" "$OUT/candidate.timing.log"; then
    echo; echo "Candidate stage timings:"; grep "timing" "$OUT/candidate.timing.log" | sed 's/^/    /'
  fi
} | tee "$OUT/bench.md"
echo "results in $OUT" >&2
