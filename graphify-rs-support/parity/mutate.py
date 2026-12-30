#!/usr/bin/env python3
"""Create a mutated candidate graph for the harness self-test.

Usage: mutate.py IN.json OUT.json [--drop-extracted 0.03] [--rename-ids 0.03] [--seed 1]

- Drops the given fraction of EXTRACTED links (chosen with a seeded RNG).
- Renames the given fraction of node ids (suffix "_mut"); edge endpoints follow the rename,
  so the renamed nodes become "missing" + "extra" in the node-ID comparison.
"""
import argparse
import json
import random


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("src")
    ap.add_argument("dst")
    ap.add_argument("--drop-extracted", type=float, default=0.03)
    ap.add_argument("--rename-ids", type=float, default=0.03)
    ap.add_argument("--seed", type=int, default=1)
    a = ap.parse_args()
    g = json.load(open(a.src, encoding="utf-8"))
    key = "links" if "links" in g else "edges"
    rng = random.Random(a.seed)
    links = g[key]
    ext_idx = [i for i, e in enumerate(links) if e.get("confidence") == "EXTRACTED"]
    drop = set(rng.sample(ext_idx, int(round(len(ext_idx) * a.drop_extracted))))
    g[key] = [e for i, e in enumerate(links) if i not in drop]
    ids = sorted({n["id"] for n in g["nodes"]})
    renamed = set(rng.sample(ids, int(round(len(ids) * a.rename_ids))))
    for n in g["nodes"]:
        if n["id"] in renamed:
            n["id"] = n["id"] + "_mut"
    for e in g[key]:
        if e.get("source") in renamed:
            e["source"] += "_mut"
        if e.get("target") in renamed:
            e["target"] += "_mut"
    json.dump(g, open(a.dst, "w", encoding="utf-8"), ensure_ascii=False)
    print(f"dropped {len(drop)} of {len(ext_idx)} EXTRACTED links; renamed {len(renamed)} of {len(ids)} node ids")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
