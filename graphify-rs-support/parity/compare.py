#!/usr/bin/env python3
"""Gate 1 + Gate 1b parity comparison for graphify-rs (definitions locked in 00-parity-matrix.md).

Usage:
  compare.py REF.json CAND.json [--out-prefix PREFIX] [--secondary FULL_BASELINE.json]
             [--gate1-tolerance 0.02] [--gate1b-threshold 0.98] [--top 20]

REF is the primary reference: Python Graphify on the restricted five-language corpus.
CAND is the graphify-rs output. Both are read as written (links, or edges as fallback).

Gate 1  : node count and EXTRACTED edge count within +/-2% of REF.
          deviation = (CAND - REF) / REF. Counts come from the final written graph.json;
          EXTRACTED = links with confidence == "EXTRACTED".
Gate 1b : node-ID Jaccard = |intersection| / |union| >= 98%.
          EXTRACTED edges as sets of (source, target, relation):
          precision = |match| / |CAND| >= 98%, recall = |match| / |REF| >= 98%.
Top-20  : nodes matched by id; missing, extra, or differing label / source_file /
          source_location / file_type. Rank = |degree_ref - degree_cand| + number of
          incident edges (undirected pair + relation) that differ; ties by node id.
INFERRED: counts, deviation, set precision/recall. Report-only, never gates.
Secondary: same Gate 1 / 1b numbers against an unrestricted full Python baseline.
          Report-only.

Writes PREFIX.json and PREFIX.md (default PREFIX = compare-report next to CAND).
Exit code 0 = PASS, 1 = FAIL, 2 = usage/input error.
"""
from __future__ import annotations

import argparse
import json
import sys
from collections import Counter, defaultdict
from pathlib import Path

NODE_DIFF_FIELDS = ("label", "source_file", "source_location", "file_type")


def load(path: str) -> dict:
    with open(path, encoding="utf-8") as f:
        g = json.load(f)
    if "links" not in g and "edges" in g:
        g["links"] = g["edges"]
    g.setdefault("links", [])
    g.setdefault("nodes", [])
    return g


def ekey(e: dict) -> tuple:
    return (e.get("source"), e.get("target"), e.get("relation"))


def edges_by_conf(g: dict, conf: str) -> set:
    return {ekey(e) for e in g["links"] if e.get("confidence") == conf}


def dev(cand: int, ref: int) -> float | None:
    return None if ref == 0 else (cand - ref) / ref


def pr(match: int, cand: int, ref: int) -> tuple[float, float]:
    precision = match / cand if cand else (1.0 if ref == 0 else 0.0)
    recall = match / ref if ref else (1.0 if cand == 0 else 0.0)
    return precision, recall


def degrees(g: dict) -> Counter:
    d: Counter = Counter()
    for e in g["links"]:
        s, t = e.get("source"), e.get("target")
        d[s] += 1
        if t != s:
            d[t] += 1
    return d


def incident(g: dict) -> dict:
    inc: dict = defaultdict(set)
    for e in g["links"]:
        s, t, r = ekey(e)
        inc[s].add((frozenset((s, t)), r))
        inc[t].add((frozenset((s, t)), r))
    return inc


def top_node_diff(ref: dict, cand: dict, top: int) -> list[dict]:
    rn = {n.get("id"): n for n in ref["nodes"]}
    cn = {n.get("id"): n for n in cand["nodes"]}
    rd, cd = degrees(ref), degrees(cand)
    ri, ci = incident(ref), incident(cand)
    rows = []
    for nid in set(rn) | set(cn):
        if nid in rn and nid in cn:
            diff_fields = [f for f in NODE_DIFF_FIELDS if rn[nid].get(f) != cn[nid].get(f)]
            if not diff_fields:
                continue
            kind = "changed:" + ",".join(diff_fields)
            sf = rn[nid].get("source_file")
        elif nid in rn:
            kind, sf = "missing", rn[nid].get("source_file")
        else:
            kind, sf = "extra", cn[nid].get("source_file")
        inc_diff = len(ri.get(nid, set()) ^ ci.get(nid, set()))
        rank = abs(rd.get(nid, 0) - cd.get(nid, 0)) + inc_diff
        rows.append({"id": nid, "source_file": sf, "kind": kind,
                     "degree_ref": rd.get(nid, 0), "degree_cand": cd.get(nid, 0),
                     "incident_edges_differing": inc_diff, "rank": rank})
    rows.sort(key=lambda r: (-r["rank"], str(r["id"])))
    return rows[:top]


def compare(ref: dict, cand: dict, tol: float, thr: float, top: int) -> dict:
    rn = {n.get("id") for n in ref["nodes"]}
    cn = {n.get("id") for n in cand["nodes"]}
    ref_nodes, cand_nodes = len(ref["nodes"]), len(cand["nodes"])
    re_, ce = edges_by_conf(ref, "EXTRACTED"), edges_by_conf(cand, "EXTRACTED")
    ri_, ci_ = edges_by_conf(ref, "INFERRED"), edges_by_conf(cand, "INFERRED")
    node_dev, edge_dev = dev(cand_nodes, ref_nodes), dev(len(ce), len(re_))
    union = rn | cn
    jacc = len(rn & cn) / len(union) if union else 1.0
    ep, er = pr(len(re_ & ce), len(ce), len(re_))
    ip, ir = pr(len(ri_ & ci_), len(ci_), len(ri_))
    g1 = (node_dev is not None and abs(node_dev) <= tol + 1e-12
          and edge_dev is not None and abs(edge_dev) <= tol + 1e-12)
    g1b = jacc >= thr - 1e-12 and ep >= thr - 1e-12 and er >= thr - 1e-12
    dup_ref = len(ref["nodes"]) - len(rn)
    dup_cand = len(cand["nodes"]) - len(cn)
    return {
        "gate1": {
            "nodes_ref": ref_nodes, "nodes_cand": cand_nodes, "nodes_deviation": node_dev,
            "extracted_edges_ref": len(re_), "extracted_edges_cand": len(ce),
            "extracted_edges_deviation": edge_dev, "tolerance": tol, "pass": g1,
        },
        "gate1b": {
            "node_id_jaccard": jacc, "node_ids_common": len(rn & cn),
            "node_ids_only_ref": len(rn - cn), "node_ids_only_cand": len(cn - rn),
            "extracted_edge_precision": ep, "extracted_edge_recall": er,
            "extracted_edges_common": len(re_ & ce),
            "extracted_edges_only_ref": len(re_ - ce), "extracted_edges_only_cand": len(ce - re_),
            "threshold": thr, "pass": g1b,
        },
        "inferred_tracking_report_only": {
            "inferred_edges_ref": len(ri_), "inferred_edges_cand": len(ci_),
            "inferred_edges_deviation": dev(len(ci_), len(ri_)),
            "inferred_edge_precision": ip, "inferred_edge_recall": ir,
        },
        "links_total": {"ref": len(ref["links"]), "cand": len(cand["links"])},
        "duplicate_node_ids": {"ref": dup_ref, "cand": dup_cand},
        "top_node_diff": top_node_diff(ref, cand, top),
        "pass": bool(g1 and g1b),
    }


def pct(x: float | None) -> str:
    return "n/a" if x is None else f"{100 * x:+.3f}%"


def ratio(x: float) -> str:
    return f"{100 * x:.3f}%"


def markdown(res: dict, ref_path: str, cand_path: str) -> str:
    g1, g1b, inf = res["gate1"], res["gate1b"], res["inferred_tracking_report_only"]
    out = [f"# graphify-rs parity: {'PASS' if res['pass'] else 'FAIL'}", "",
           f"- reference: {ref_path}", f"- candidate: {cand_path}", "",
           "## Gate 1: counts (+/-{:.0%})".format(g1["tolerance"]), "",
           "| metric | ref | cand | deviation |", "|---|---:|---:|---:|",
           f"| nodes | {g1['nodes_ref']} | {g1['nodes_cand']} | {pct(g1['nodes_deviation'])} |",
           f"| EXTRACTED edges | {g1['extracted_edges_ref']} | {g1['extracted_edges_cand']} | {pct(g1['extracted_edges_deviation'])} |",
           "", f"Gate 1: {'PASS' if g1['pass'] else 'FAIL'}", "",
           "## Gate 1b: set parity (>= {:.0%})".format(g1b["threshold"]), "",
           "| metric | value | detail |", "|---|---:|---|",
           f"| node-ID Jaccard | {ratio(g1b['node_id_jaccard'])} | common {g1b['node_ids_common']}, only ref {g1b['node_ids_only_ref']}, only cand {g1b['node_ids_only_cand']} |",
           f"| EXTRACTED edge precision | {ratio(g1b['extracted_edge_precision'])} | cand-only {g1b['extracted_edges_only_cand']} |",
           f"| EXTRACTED edge recall | {ratio(g1b['extracted_edge_recall'])} | ref-only {g1b['extracted_edges_only_ref']} |",
           "", f"Gate 1b: {'PASS' if g1b['pass'] else 'FAIL'}", "",
           "## INFERRED (tracking only, not gated)", "",
           "| ref | cand | deviation | precision | recall |", "|---:|---:|---:|---:|---:|",
           f"| {inf['inferred_edges_ref']} | {inf['inferred_edges_cand']} | {pct(inf['inferred_edges_deviation'])} | {ratio(inf['inferred_edge_precision'])} | {ratio(inf['inferred_edge_recall'])} |",
           ""]
    if res.get("secondary_full_baseline_report_only"):
        s = res["secondary_full_baseline_report_only"]
        out += ["## Secondary: vs unrestricted full Python baseline (report only)", "",
                "| nodes dev | EXTRACTED dev | node Jaccard | edge precision | edge recall |",
                "|---:|---:|---:|---:|---:|",
                f"| {pct(s['gate1']['nodes_deviation'])} | {pct(s['gate1']['extracted_edges_deviation'])} | {ratio(s['gate1b']['node_id_jaccard'])} | {ratio(s['gate1b']['extracted_edge_precision'])} | {ratio(s['gate1b']['extracted_edge_recall'])} |",
                ""]
    out += ["## Top-20 node diff", "",
            "| rank | id | source_file | kind | degree ref | degree cand | incident diff |",
            "|---:|---|---|---|---:|---:|---:|"]
    for r in res["top_node_diff"]:
        out.append(f"| {r['rank']} | {r['id']} | {r['source_file'] or ''} | {r['kind']} | {r['degree_ref']} | {r['degree_cand']} | {r['incident_edges_differing']} |")
    if not res["top_node_diff"]:
        out.append("| | (none) | | | | | |")
    out.append("")
    return "\n".join(out)


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("ref")
    ap.add_argument("cand")
    ap.add_argument("--out-prefix")
    ap.add_argument("--secondary")
    ap.add_argument("--gate1-tolerance", type=float, default=0.02)
    ap.add_argument("--gate1b-threshold", type=float, default=0.98)
    ap.add_argument("--top", type=int, default=20)
    a = ap.parse_args()
    try:
        ref, cand = load(a.ref), load(a.cand)
    except Exception as exc:
        print(f"compare.py: cannot read input: {exc}", file=sys.stderr)
        return 2
    res = compare(ref, cand, a.gate1_tolerance, a.gate1b_threshold, a.top)
    if a.secondary:
        res["secondary_full_baseline_report_only"] = compare(load(a.secondary), cand, a.gate1_tolerance,
                                                             a.gate1b_threshold, 0)
        res["secondary_full_baseline_report_only"].pop("top_node_diff", None)
    res["ref_path"], res["cand_path"] = a.ref, a.cand
    prefix = a.out_prefix or str(Path(a.cand).with_suffix("")) + ".compare"
    Path(prefix + ".json").write_text(json.dumps(res, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    md = markdown(res, a.ref, a.cand)
    Path(prefix + ".md").write_text(md, encoding="utf-8")
    print(md)
    print(f"wrote {prefix}.json and {prefix}.md", file=sys.stderr)
    return 0 if res["pass"] else 1


if __name__ == "__main__":
    sys.exit(main())
