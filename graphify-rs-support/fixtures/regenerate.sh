#!/usr/bin/env bash
# Regenerate golden graph.json for every fixture with Python Graphify v0.9.137.
# Usage: regenerate.sh [GRAPHIFY_EXE] [--check]
#   GRAPHIFY_EXE defaults to "graphify" on PATH.
#   --check regenerates into temp dirs and fails if any saved graph differs.
# Output per fixture:
#   <lang>/graph.json      canonical built graph, no clustering (use this as reference)
#   <lang>/graph.raw.json  exact output of: graphify update <copy> --no-cluster
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
GFY=graphify
CHECK=0
for arg in "$@"; do
  case "$arg" in
    --check) CHECK=1 ;;
    -h|--help) sed -n 2,11p "$0"; exit 0 ;;
    *) GFY="$arg" ;;
  esac
done
command -v "$GFY" >/dev/null 2>&1 || { echo "graphify executable not found: $GFY" >&2; exit 2; }
case "$GFY" in
  */*) GFY="$(cd "$(dirname "$GFY")" && pwd)/$(basename "$GFY")" ;;
  *) GFY=$(command -v "$GFY") ;;
esac
PYBIN="$(dirname "$GFY")/python"
[ -x "$PYBIN" ] || PYBIN=python3
TMP=$(mktemp -d "/tmp/graphify-fixtures.XXXXXX")
trap 'rm -rf "$TMP"' EXIT
"$PYBIN" - <<'PY'
import sys
from importlib.metadata import version
print("graphify", version("graphifyy"), "tree-sitter-blood", end=" ")
try:
    print(version("tree-sitter-blood"))
except Exception:
    print("MISSING")
    sys.exit("tree-sitter-blood is required: Blood fixtures must use the AST path")
from graphify.extractors.blood_ts import ts_blood_available
if not ts_blood_available():
    sys.exit("Blood AST extractor unavailable")
PY
status=0
for lang in rust python ts swift blood ids; do
  work="$TMP/$lang"
  mkdir -p "$work"
  (cd "$HERE/$lang" && tar -cf - --exclude=./graphify-out --exclude=./graph.json --exclude=./graph.raw.json --exclude=./graph.golden.json --exclude=./regenerate.sh --exclude=__pycache__ .) | (cd "$work" && tar -xf -)
  if [ "$lang" = blood ]; then
    (cd "$work" && "$PYBIN" - "$work" <<'PY'
import sys
from pathlib import Path
import graphify.extractors.blood_ts as b
from importlib.metadata import version
assert version("tree-sitter-blood") == "0.1.4", "expected tree-sitter-blood 0.1.4"
def no_regex(p):
    raise AssertionError(f"Blood regex fallback used for {p}")
b._extract_blood_regex = no_regex
files = sorted(Path(sys.argv[1]).rglob("*.blood"))
for p in files:
    r = b.extract_blood(p)
    assert r and r.get("nodes"), p
# Verify through the corpus-level pipeline as well, with subprocess workers disabled.
from graphify.extract import extract
res = extract(files, root=Path(sys.argv[1]), cache_root=Path(sys.argv[1]), parallel=False)
assert res["nodes"]
print(f"blood: AST extractor verified on {len(files)} files; regex fallback not used")
PY
)
    rm -rf "$work/graphify-out"
  fi
  (cd "$work" && "$GFY" update . --no-cluster > "$TMP/$lang.log" 2>&1) || { cat "$TMP/$lang.log" >&2; exit 1; }
  "$PYBIN" "$HERE/canonicalize.py" "$work/graphify-out/graph.json" "$work/../$lang.final.json" "$work"
  "$PYBIN" - "$work" "$HERE/$lang" "$CHECK" "$lang" <<'PY' || status=1
import json, sys
from pathlib import Path
work, dest, check, lang = Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3] == "1", sys.argv[4]
pairs = [
    ("graph.json", json.loads((work.parent / (lang + ".final.json")).read_text())),
    ("graph.raw.json", json.loads((work / "graphify-out" / "graph.json").read_text())),
]
for name, data in pairs:
    text = json.dumps(data, indent=2, ensure_ascii=False) + chr(10)
    if str(work) in text:
        sys.exit(f"absolute temp path leaked into {lang}/{name}")
    target = dest / name
    if check:
        old = json.loads(target.read_text()) if target.exists() else None
        if old != data:
            print(f"DIFF {lang}/{name}", file=sys.stderr)
            sys.exit(1)
    else:
        target.write_text(text, encoding="utf-8")
final = pairs[0][1]
print(f"{lang}: {len(final['nodes'])} nodes, {len(final['links'])} links ({'checked' if check else 'written'})")
PY
done
exit "$status"
