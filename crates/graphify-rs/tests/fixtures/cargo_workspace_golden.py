"""Regenerate cargo_workspace_golden.json with Python Graphify 0.9.137.

usage: <venv with graphify>/bin/python cargo_workspace_golden.py

The corpus is copied out of this repository first: Python reads absolute paths,
so a Cargo.toml above the corpus would change the result.
"""

import json
import shutil
import subprocess
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
NODE_FIELDS = (
    "id",
    "label",
    "file_type",
    "source_file",
    "source_location",
    "type",
    "ecosystem",
    "version",
)
EDGE_FIELDS = (
    "source",
    "target",
    "relation",
    "context",
    "confidence",
    "confidence_score",
    "source_file",
    "source_location",
    "weight",
)


def rows(items, fields):
    kept = [{k: item[k] for k in fields if item.get(k) is not None} for item in items]
    for item in kept:
        if "confidence" in item and "confidence_score" not in item:
            item["confidence_score"] = {"EXTRACTED": 1.0, "INFERRED": 0.55, "AMBIGUOUS": 0.2}[
                item["confidence"]
            ]
    return sorted(kept, key=lambda item: json.dumps(item, sort_keys=True))


def main():
    with tempfile.TemporaryDirectory() as scratch:
        root = Path(scratch).resolve() / "repo"
        out = Path(scratch).resolve() / "out"
        shutil.copytree(HERE / "cargo_workspace", root)
        subprocess.run(
            ["graphify", "extract", str(root), "--out", str(out), "--no-cluster", "--code-only"],
            check=True,
        )
        graph = json.loads((out / "graphify-out" / "graph.json").read_text())
    links = graph["links"] if "links" in graph else graph["edges"]
    body = {"nodes": rows(graph["nodes"], NODE_FIELDS), "links": rows(links, EDGE_FIELDS)}
    (HERE / "cargo_workspace_golden.json").write_text(json.dumps(body, indent=2) + "\n")


if __name__ == "__main__":
    main()
