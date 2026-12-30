#!/usr/bin/env python3
"""Gate 2: Python CLI compatibility of a graphify-rs graph.json (locked definition).

Usage:
  queries.py --graphify <exe> REF.json CAND.json [--seed 20261230] [--random 20]
             [--out-prefix PREFIX] [--queries FILE] [--no-required]
             [--path-query "FROM::TO"] [--blood-query Q] [--timeout 120]

Runs the ORIGINAL Python CLI directly on each graph:
  graphify explain "<query>" --all --graph <graph>
  graphify path "<a>" "<b>" --graph <graph>

Query set:
  1. required: crates/daemon/src/turn/profile.rs::effective()  (must give exactly 9 connections)
  2. one explain per language present in REF (Rust, Swift, TypeScript, Python, Blood),
     chosen deterministically: the symbol node (label ends with "()") with the highest
     degree, ties by id. Skipped with a note when the language has no node in REF.
  3. --random N (default 20) nodes sampled from the sorted REF node ids with random.Random(seed).
  4. at least one path query (default: effective() -> domains_of() when both exist,
     otherwise the endpoints of the first EXTRACTED calls edge in sorted order).
  5. optional --blood-query for U5.
  Extra queries can be given in --queries FILE (one per line).

Exact match (per the locked definition): same resolved node identity (ID line) and the same
multiset of directed connections, each connection = (direction, neighbour label, relation,
confidence incl. score, location). The "Community:" line is ignored, and connection order is
ignored. Exit status of the CLI must also agree.

Also reports INFERRED recall of CAND vs REF (report-only).
Writes PREFIX.json and PREFIX.md. Exit 0 = PASS, 1 = FAIL, 2 = usage error.
"""
from __future__ import annotations

import argparse
import json
import os
import random
import re
import subprocess
import sys
from collections import Counter
from pathlib import Path

REQUIRED = "crates/daemon/src/turn/profile.rs::effective()"
LANG_EXT = {
    "rust": (".rs",),
    "swift": (".swift",),
    "typescript": (".ts", ".tsx", ".mts", ".cts"),
    "python": (".py",),
    "blood": (".blood",),
}
CONN_RE = re.compile(r"^\s+(-->|<--)\s+(.*?)\s+\[([^\]]*)\]\s+\[([^\]]*)\](?:\s+(.*))?$")


def load(path: str) -> dict:
    g = json.load(open(path, encoding="utf-8"))
    if "links" not in g and "edges" in g:
        g["links"] = g["edges"]
    g.setdefault("links", [])
    return g


def run(exe: str, args: list[str], timeout: float) -> tuple[int, str]:
    env = dict(os.environ)
    env.setdefault("NO_COLOR", "1")
    try:
        p = subprocess.run([exe, *args], capture_output=True, text=True, timeout=timeout, env=env)
    except subprocess.TimeoutExpired:
        return 124, "<timeout>"
    return p.returncode, p.stdout


def parse_explain(out: str) -> dict:
    node_id = None
    conns = []
    in_conns = False
    for line in out.splitlines():
        if line.startswith("  ID:"):
            node_id = line.split(":", 1)[1].strip()
        elif line.startswith("Connections"):
            in_conns = True
        elif in_conns:
            m = CONN_RE.match(line)
            if m:
                conns.append((m.group(1), m.group(2), m.group(3), m.group(4), (m.group(5) or "").strip()))
            elif line.strip().startswith("..."):
                conns.append(("TRUNCATED", line.strip(), "", "", ""))
    return {"id": node_id, "connections": sorted(conns), "raw": out}


def degrees(g: dict) -> Counter:
    d: Counter = Counter()
    for e in g["links"]:
        d[e.get("source")] += 1
        if e.get("target") != e.get("source"):
            d[e.get("target")] += 1
    return d


def pick_language_queries(ref: dict) -> dict:
    deg = degrees(ref)
    picks = {}
    for lang, exts in LANG_EXT.items():
        cands = [n for n in ref["nodes"]
                 if str(n.get("source_file") or "").lower().endswith(exts)
                 and str(n.get("label") or "").endswith(")")
                 and n.get("file_type") == "code"]
        if not cands:
            picks[lang] = None
            continue
        best = sorted(cands, key=lambda n: (-deg.get(n["id"], 0), n["id"]))[0]
        picks[lang] = best["id"]
    return picks


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--graphify", required=True)
    ap.add_argument("ref")
    ap.add_argument("cand")
    ap.add_argument("--seed", type=int, default=20261230)
    ap.add_argument("--random", type=int, default=20)
    ap.add_argument("--out-prefix")
    ap.add_argument("--queries")
    ap.add_argument("--no-required", action="store_true", help="skip the effective() query (non-Shrike corpora)")
    ap.add_argument("--path-query")
    ap.add_argument("--blood-query")
    ap.add_argument("--timeout", type=float, default=300)
    a = ap.parse_args()

    ref, cand = load(a.ref), load(a.cand)
    ref_ids = {n["id"] for n in ref["nodes"]}
    queries: list[tuple[str, str]] = []
    notes: list[str] = []
    if not a.no_required:
        queries.append(("required", REQUIRED))
    for lang, q in pick_language_queries(ref).items():
        if q is None:
            notes.append("language " + lang + ": no symbol node in reference, skipped")
        else:
            queries.append(("language:" + lang, q))
    if a.blood_query:
        queries.append(("blood", a.blood_query))
    pool = sorted(ref_ids)
    rng = random.Random(a.seed)
    for nid in rng.sample(pool, min(a.random, len(pool))):
        queries.append(("random", nid))
    if a.queries:
        for line in Path(a.queries).read_text(encoding="utf-8").splitlines():
            if line.strip():
                queries.append(("extra", line.strip()))

    rows = []
    for kind, q in queries:
        rc_r, out_r = run(a.graphify, ["explain", q, "--all", "--graph", a.ref], a.timeout)
        rc_c, out_c = run(a.graphify, ["explain", q, "--all", "--graph", a.cand], a.timeout)
        pr, pc = parse_explain(out_r), parse_explain(out_c)
        same = rc_r == rc_c and pr["id"] == pc["id"] and pr["connections"] == pc["connections"]
        row = {"kind": kind, "query": q, "ref_exit": rc_r, "cand_exit": rc_c,
               "ref_id": pr["id"], "cand_id": pc["id"],
               "ref_connections": len(pr["connections"]), "cand_connections": len(pc["connections"]),
               "match": same}
        if kind == "required":
            row["required_nine"] = len(pr["connections"]) == 9 and len(pc["connections"]) == 9
            row["match"] = same and row["required_nine"]
        if not row["match"]:
            row["ref_only"] = sorted((Counter(pr["connections"]) - Counter(pc["connections"])).elements())
            row["cand_only"] = sorted((Counter(pc["connections"]) - Counter(pr["connections"])).elements())
        rows.append(row)

    if a.path_query and "::" in a.path_query:
        pa, pb = a.path_query.split("::", 1)
    elif "crates_daemon_src_turn_profile_effective" in ref_ids:
        pa, pb = REQUIRED, "domains_of()"
    else:
        calls = sorted((e["source"], e["target"]) for e in ref["links"]
                       if e.get("relation") == "calls" and e.get("confidence") == "EXTRACTED")
        pa, pb = calls[0] if calls else (pool[0], pool[-1])
    prc_r, pout_r = run(a.graphify, ["path", pa, pb, "--graph", a.ref], a.timeout)
    prc_c, pout_c = run(a.graphify, ["path", pa, pb, "--graph", a.cand], a.timeout)
    path_row = {"from": pa, "to": pb, "ref_exit": prc_r, "cand_exit": prc_c,
                "ref_output": pout_r.strip(), "cand_output": pout_c.strip(),
                "match": prc_r == prc_c and pout_r.strip() == pout_c.strip()}

    def inf(g):
        return {(e.get("source"), e.get("target"), e.get("relation")) for e in g["links"]
                if e.get("confidence") == "INFERRED"}
    ir, ic = inf(ref), inf(cand)
    inferred = {"ref": len(ir), "cand": len(ic), "common": len(ir & ic),
                "recall": (len(ir & ic) / len(ir)) if ir else None,
                "precision": (len(ir & ic) / len(ic)) if ic else None}

    matched = sum(r["match"] for r in rows)
    exact_rate = matched / len(rows) if rows else 0.0
    required_ok = all(r["match"] for r in rows if r["kind"] == "required")
    passed = matched == len(rows) and path_row["match"] and required_ok
    res = {"pass": passed, "explain_queries": len(rows), "explain_matched": matched,
           "exact_match_rate": exact_rate, "seed": a.seed, "rows": rows, "path": path_row,
           "inferred_report_only": inferred, "notes": notes, "ref": a.ref, "cand": a.cand,
           "graphify": a.graphify}

    md = ["# Gate 2 (Python CLI compatibility): " + ("PASS" if passed else "FAIL"), "",
          "- graphify: " + a.graphify, "- reference: " + a.ref, "- candidate: " + a.cand,
          "- explain exact-match rate: %d/%d = %.2f%% (seed %d)" % (matched, len(rows), 100 * exact_rate, a.seed), ""]
    md += ["- note: " + n for n in notes]
    md += ["", "| kind | query | ref id | cand id | ref conns | cand conns | result |",
           "|---|---|---|---|---:|---:|---|"]
    for r in rows:
        md.append("| %s | %s | %s | %s | %d | %d | %s |" % (r["kind"], r["query"], r["ref_id"], r["cand_id"],
                                                         r["ref_connections"], r["cand_connections"],
                                                         "PASS" if r["match"] else "FAIL"))
    md += ["", "path %s -> %s: %s" % (path_row["from"], path_row["to"], "PASS" if path_row["match"] else "FAIL"), "",
           "    ref : " + path_row["ref_output"].replace(chr(10), " | "),
           "    cand: " + path_row["cand_output"].replace(chr(10), " | "), "",
           "INFERRED (report-only): ref %d, cand %d, recall %s" % (
               inferred["ref"], inferred["cand"],
               "n/a" if inferred["recall"] is None else "%.2f%%" % (100 * inferred["recall"])), ""]
    for r in rows:
        if not r["match"]:
            md += ["diff for " + r["query"] + ":",
                   "    ref-only : " + json.dumps(r.get("ref_only"), ensure_ascii=False),
                   "    cand-only: " + json.dumps(r.get("cand_only"), ensure_ascii=False)]
    prefix = a.out_prefix or str(Path(a.cand).with_suffix("")) + ".gate2"
    Path(prefix + ".json").write_text(json.dumps(res, indent=2, ensure_ascii=False) + chr(10), encoding="utf-8")
    Path(prefix + ".md").write_text(chr(10).join(md) + chr(10), encoding="utf-8")
    print(chr(10).join(md))
    return 0 if passed else 1


if __name__ == "__main__":
    sys.exit(main())
