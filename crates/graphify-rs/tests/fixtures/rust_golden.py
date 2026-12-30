"""Regenerate rust_golden.json with Python Graphify 0.9.137.

usage: <venv with graphify>/bin/python rust_golden.py

The corpus is copied out of this repository first: Python reads absolute paths,
so a `tests` directory or a Cargo.toml above the corpus would change the result.
"""

import json
import os
import shutil
import tempfile
from pathlib import Path

from graphify.build import dedupe_edges, dedupe_nodes, disambiguate_file_labels_in_nodes
from graphify.extract import extract

HERE = Path(__file__).resolve().parent
SCORES = {"EXTRACTED": 1.0, "INFERRED": 0.55, "AMBIGUOUS": 0.2}
NODE_FIELDS = (
    "id", "label", "file_type", "source_file", "source_location",
    "_rust_declaration_count", "_rust_impl_key", "_rust_ret",
)
EDGE_FIELDS = (
    "source", "target", "relation", "context", "confidence", "confidence_score",
    "source_file", "source_location", "weight", "also_seen", "_rust_use_module_path",
)


def rows(items, fields):
    kept = [{k: item[k] for k in fields if item.get(k) is not None} for item in items]
    return sorted(json.dumps(item, sort_keys=True) for item in kept)


def main():
    with tempfile.TemporaryDirectory() as scratch:
        root = Path(scratch).resolve() / "repo"
        shutil.copytree(HERE / "rust", root)
        os.chdir(scratch)
        files = sorted(
            (
                path
                for path in root.rglob("*")
                if path.is_file()
                and (path.suffix == ".rs" or path.name.lower() == "cargo.toml")
            ),
            key=lambda path: path.relative_to(root).as_posix(),
        )
        graph = extract(files, cache_root=Path(scratch), root=root, parallel=False)
    nodes, edges = dedupe_nodes(graph["nodes"]), dedupe_edges(graph["edges"])
    disambiguate_file_labels_in_nodes(nodes)
    for edge in edges:
        edge.setdefault("confidence_score", SCORES[edge["confidence"]])
    body = ",\n".join(
        f'"{name}": [\n' + ",\n".join(rows(items, fields)) + "\n]"
        for name, items, fields in (("nodes", nodes, NODE_FIELDS), ("links", edges, EDGE_FIELDS))
    )
    (HERE / "rust_golden.json").write_text("{\n" + body + "\n}\n")


if __name__ == "__main__":
    main()
