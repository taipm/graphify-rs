#!/usr/bin/env python3
"""Turn a raw `graphify update --no-cluster` graph.json into the canonical built
graph.json (what a clustered `graphify update` writes) WITHOUT clustering.

Why: `--no-cluster` dumps the raw merged extraction. It keeps parallel edges
between the same node pair (different relations, or the reverse direction), which
the build step collapses because it stores an undirected simple nx.Graph. On
Shrike 8017222c the raw dump has 94,292 edges vs 93,176 in the built graph.
build_from_json() + to_json() with no communities reproduces the built graph:
same node ids, same (source, target, relation) edge set, no community fields.

Usage: canonicalize.py RAW_GRAPH_JSON OUT_GRAPH_JSON [ROOT]
"""
import json
import sys

from graphify.build import build_from_json
from graphify.export import to_json


def main() -> int:
    if len(sys.argv) < 3:
        print(__doc__, file=sys.stderr)
        return 2
    raw = json.load(open(sys.argv[1], encoding="utf-8"))
    root = sys.argv[3] if len(sys.argv) > 3 else None
    graph = build_from_json(raw, root=root)
    ok = to_json(graph, {}, sys.argv[2], force=True)
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
