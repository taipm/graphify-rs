#!/usr/bin/env python3
"""Build the graphify-rs reference-corpus manifest (locked definition, 00-parity-matrix.md).

Lists the source files of the five in-scope languages that Python Graphify's own
detect() discovers in CORPUS (so .gitignore / .graphifyignore / symlink rules are
exactly Python's), plus the resolution-configuration files Cargo.toml,
tsconfig.json and package.json (and pnpm-lock.yaml when detect() reports it as a
resolution input). Every entry carries the SHA-256 of the file bytes.

Usage:
  manifest.py CORPUS [--out manifest.json] [--materialize DIR] [--python-detect auto|on|off]

Output JSON:
  {"corpus": ..., "languages": {...}, "files": [{"path", "sha256", "bytes", "kind"}],
   "counts": {...}, "manifest_sha256": ...}
manifest_sha256 = SHA-256 of "<path>\0<sha256>\n" lines, paths sorted bytewise
(repo-relative POSIX). Use the same manifest for both implementations.

--materialize DIR copies exactly the listed files (same relative paths) into DIR,
producing the restricted corpus the primary reference is generated from.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import shutil
import sys
from pathlib import Path

LANG_EXT = {
    "rust": {".rs"},
    "swift": {".swift"},
    "typescript": {".ts", ".tsx", ".mts", ".cts"},
    "python": {".py"},
    "blood": {".blood"},
}
EXT_LANG = {e: lang for lang, exts in LANG_EXT.items() for e in exts}
CONFIG_NAMES = {"Cargo.toml", "tsconfig.json", "package.json"}
SKIP_DIRS = {".git", "graphify-out", "node_modules", "target", ".venv", "venv", "__pycache__"}


def sha256_file(p: Path) -> str:
    h = hashlib.sha256()
    with open(p, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def detect_code_files(corpus: Path, mode: str) -> tuple[list[Path], list[str], str]:
    """Return (code files, resolution inputs, method)."""
    if mode in ("auto", "on"):
        try:
            from graphify.detect import detect  # type: ignore
        except Exception as exc:  # pragma: no cover
            if mode == "on":
                raise SystemExit(f"graphify.detect unavailable: {exc}")
        else:
            d = detect(corpus)
            code = [Path(p) for p in d["files"].get("code", [])]
            res = [str(p) for p in d.get("resolution_inputs", [])]
            return code, res, "graphify.detect.detect"
    # Fallback walker: approximates detect() (gitignore respected through git when possible).
    import subprocess
    files: list[Path] = []
    try:
        out = subprocess.run(
            ["git", "-C", str(corpus), "ls-files", "-co", "--exclude-standard", "-z"],
            capture_output=True, check=True,
        ).stdout.decode("utf-8", "surrogateescape")
        files = [corpus / p for p in out.split(chr(0)) if p]
    except Exception:
        for dp, dns, fns in os.walk(corpus):
            dns[:] = [x for x in dns if x not in SKIP_DIRS]
            files.extend(Path(dp) / f for f in fns)
    files = [f for f in files if f.is_file() and not f.is_symlink()
             and not (set(f.relative_to(corpus).parts[:-1]) & SKIP_DIRS)]
    return files, [], "fallback-walk"


def rel_posix(p: Path, root: Path) -> str:
    try:
        return p.relative_to(root).as_posix()
    except ValueError:
        return Path(os.path.relpath(p, root)).as_posix()


def walk_configs(corpus: Path) -> list[Path]:
    out = []
    for dp, dns, fns in os.walk(corpus):
        dns[:] = [x for x in dns if x not in SKIP_DIRS]
        for f in fns:
            if f in CONFIG_NAMES:
                out.append(Path(dp) / f)
    return out


def build_manifest(corpus: Path, mode: str = "auto") -> dict:
    corpus = corpus.resolve()
    code, res_inputs, method = detect_code_files(corpus, mode)
    entries: dict[str, dict] = {}
    for p in code:
        lang = EXT_LANG.get(p.suffix.lower())
        if not lang or not p.is_file():
            continue
        rel = rel_posix(p, corpus)
        entries[rel] = {"path": rel, "sha256": sha256_file(p), "bytes": p.stat().st_size,
                        "kind": "source", "language": lang}
    configs = set(walk_configs(corpus))
    for r in res_inputs:
        rp = Path(r)
        if rp.is_file():
            configs.add(rp)
    for p in configs:
        rel = rel_posix(p, corpus)
        if rel in entries:
            continue
        entries[rel] = {"path": rel, "sha256": sha256_file(p), "bytes": p.stat().st_size,
                        "kind": "config" if p.name in CONFIG_NAMES else "resolution_input"}
    files = [entries[k] for k in sorted(entries, key=lambda s: s.encode("utf-8"))]
    h = hashlib.sha256()
    for e in files:
        h.update(f"{e['path']}{chr(0)}{e['sha256']}\n".encode("utf-8"))
    counts = {"source": sum(e["kind"] == "source" for e in files),
              "config": sum(e["kind"] == "config" for e in files),
              "resolution_input": sum(e["kind"] == "resolution_input" for e in files)}
    for lang in LANG_EXT:
        counts[lang] = sum(e.get("language") == lang for e in files)
    return {"corpus": str(corpus), "discovery": method, "languages": {k: sorted(v) for k, v in LANG_EXT.items()},
            "counts": counts, "files": files, "manifest_sha256": h.hexdigest()}


def materialize(manifest: dict, dest: Path) -> None:
    src = Path(manifest["corpus"])
    for e in manifest["files"]:
        d = dest / e["path"]
        d.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(src / e["path"], d)


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("corpus")
    ap.add_argument("--out")
    ap.add_argument("--materialize")
    ap.add_argument("--python-detect", choices=["auto", "on", "off"], default="auto")
    a = ap.parse_args()
    m = build_manifest(Path(a.corpus), a.python_detect)
    text = json.dumps(m, indent=2, ensure_ascii=False) + "\n"
    if a.out:
        Path(a.out).write_text(text, encoding="utf-8")
    else:
        sys.stdout.write(text)
    if a.materialize:
        materialize(m, Path(a.materialize))
    print(f"manifest: {m['counts']} sha256={m['manifest_sha256']} discovery={m['discovery']}", file=sys.stderr)
    return 0


if __name__ == "__main__":
    sys.exit(main())
