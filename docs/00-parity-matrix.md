# Graphify-rs parity matrix

Reference: Graphify `v0.9.137`, commit `1ecd1cd3829bd02332ef0f11e3ea66ded9602560`. Upstream paths below are relative to that repository. Corpus: Shrike `8017222cd28f9576f2cfadc43e58af6e8640bc63`.

graphify-rs rewrites only code extraction and the cross-file resolution needed to produce a Graphify-compatible `graphify-out/graph.json`. Languages: Rust, Swift, TypeScript (including TSX), Python, and Blood. Blood is implemented in a separate unit, U5, after U4. U1 through U4 implement the first four languages.

## Matrix

| capability | upstream location | in scope | acceptance metric |
|---|---|---|---|
| File discovery, `.gitignore`, `.graphifyignore`, default exclusion of symlinks and `graphify-out` | `graphify/detect.py:2224-2644` | parity | Same set of in-scope source files as Python on the benchmark corpus; fixture tests for nested ignore rules, deleted files and symlinks pass. |
| Rust extraction: functions, structs, enums, variants, traits, unions, aliases, constants, statics, macros, impls, calls, type references, `use` | `graphify/extractors/rust.py:401-1477` | parity | Rust fixtures match Python nodes and EXTRACTED edges; overall counts pass Gate 1. Rust accounts for 70,573 of 86,718 EXTRACTED edges in the saved baseline. |
| Python extraction: classes, functions, nested functions, methods, decorators, annotations, imports, calls, inheritance | `graphify/extract.py:966-1173`, `graphify/extract.py:1598-1610`, `graphify/extract.py:2500-2502`, `graphify/extractors/engine.py:11558` | parity | Python fixtures match Python reference output, including aliases and relative imports. |
| TypeScript and TSX extraction: classes, interfaces, enums, type aliases, namespaces, methods, function-valued constants, imports, re-exports, JSX calls | `graphify/extract.py:1176`, `graphify/extract.py:1633-1679`, `graphify/extract.py:2592-2610` | parity | `.ts`, `.tsx`, `.mts`, `.cts` fixtures pass; JSX component usage is recorded as a call. |
| Swift extraction: classes, structs, enums, protocols, extensions, initializers, imports, calls, conformances | `graphify/extract.py:1954`, `graphify/extract.py:1983`, `graphify/extract.py:5239-5253`, `graphify/extract.py:6151`, `graphify/swift_dispatch.py:1-46` | parity | Swift fixtures pass, including extensions in separate files and protocol conformance. |
| Blood extraction (U5, after U4): `.blood` files, AST extraction | `graphify/detect.py:48`, `pyproject.toml:133`, `graphify/extractors/blood_ts.py:253`, `graphify/extractors/blood_ts.py:552`, `tests/test_blood_ast_extractor.py`, `tests/test_blood_extractor.py` | parity | Implement in U5 against the upstream AST extractor. Vendor `src/` from the PyPI `tree-sitter-blood` 0.1.4 sdist (Graphify-Labs fork, MIT; `parser.c`, `scanner.c`, `node-types.json`, ABI 15) into a small `-sys`-style crate built with `cc`, retaining the MIT LICENSE. Do not use crates.io `tree-sitter-blood` 0.0.2 (LegacyCodeHQ) or `fcg-tree-sitter-blood` 0.1.0 (anomalyco), which are different grammars. Load the grammar with the pinned tree-sitter runtime; compare Rust and Python graphs on a real Blood corpus recorded in U5, using the Gate 1 and Gate 1b thresholds. |
| Blood regex fallback | `graphify/extractors/blood.py:254`, `tests/test_blood_extractor.py` | out of scope | Rust does not implement the regex fallback. The Python reference must use the Blood AST extractor. |
| Node IDs, labels, source paths and collision handling | `graphify/ids.py:65-254`, `graphify/extractors/resolution.py:1257`, `graphify/build.py:1159-1168` | parity | Exact ID and label match for the core fixtures, including Unicode, case collisions and same-stem files with different extensions; Gate 1 reports a top-20 node diff. |
| Cross-file imports and symbol resolution | `graphify/extractors/resolution.py:72-1006`, `graphify/extractors/resolution.py:3894-3967`, `graphify/extractors/resolution.py:4740`, `graphify/symbol_resolution.py:243`, `graphify/symbol_resolution.py:424`, `graphify/extract.py:12283-12352` | parity | Gate 1; resolved import and call fixtures pass for all four languages. Read `Cargo.toml`, `tsconfig.json`, `package.json` as resolution inputs when needed. `Cargo.toml` also emits package nodes. |
| INFERRED edges: cross-file calls, typed receiver calls, macro-argument calls, indirect calls, dispatch | `graphify/extract.py:14394`, `graphify/extractors/rust.py:299-329`, `graphify/extractors/rust.py:1195-1398`, `graphify/resolver_registry.py:59-88` | parity | At minimum, reproduce every INFERRED edge needed by Gate 2. Track INFERRED drift and recall as report-only metrics; INFERRED edges do not enter the ±2% EXTRACTED count gate. |
| External stubs, deduplication and undirected-storage edge collapsing | `graphify/build.py:393-587`, `graphify/build.py:1355-1413`, `graphify/build.py:1816-2683` | parity | Every edge endpoint exists in `nodes`; no duplicate node IDs; counts are measured after merging, as in the final Python graph. |
| Write `graphify-out/graph.json` compatible with original `graphify explain` and `graphify path` | `graphify/validate.py:4-7`, `graphify/export.py:386-640`, `graphify/cli.py:3157-3359`, `graphify/cli.py:3360-3486` | parity | Top-level `directed`, `multigraph`, `graph`, `nodes`, `links`, `hyperedges`; nodes require `id`, `label`, `file_type`, `source_file`; edges require `source`, `target`, `relation`, `confidence`, `source_file`. Gate 2 passes directly on Rust output. |
| Parallel extraction | `graphify/extract.py:14108`, `graphify/extract.py:14288`, `graphify/extract.py:14635-14647` | parity | Release build uses multiple threads; repeated runs on the same input produce identical JSON. Report Gate 3 timings. |
| Per-file content-hash cache and incremental update | `graphify/detect.py:2885-2912`, `graphify/detect.py:3299-3448`, `graphify/cache.py:609-731`, `graphify/cache.py:1426-1472`, `graphify/cache.py:1494-1608` | parity | Only added or changed files are re-extracted; unchanged files are cache hits; deleted files disappear. After modifying, adding and deleting files, output equals a clean full build. Corrupt cache entries are treated as misses. |
| Clustering, community names and `graph.html` | `graphify/cluster.py:494-518`, `graphify/cluster.py:567-773`, `graphify/cli.py:3683`, `graphify/exporters/html.py:675-831` | out of scope | Retained as an optional, separately timed Python post-process. After `graphify cluster-only`, Python generates `graph.html` and preserves the node and edge counts. |
| Extraction of Markdown, JSON, YAML, TOML, shell, CSS, JavaScript and other languages | `graphify/detect.py:48-52`, `graphify/extract.py:13866` | out of scope | Rust skips these as extraction inputs, except `Cargo.toml` package manifests, which emit `pkg_<name>` nodes and `depends_on` edges. `tsconfig.json` and `package.json` remain resolution configuration. Report their contribution to the secondary full-baseline comparison. |
| LLM passes for docs, PDF, video and audio; semantic deduplication | `graphify/llm.py`, `graphify/transcribe.py`, `graphify/dedup.py:1134` | out of scope | No LLM calls or API keys required. |
| MCP server | `graphify/serve.py` | out of scope | No implementation in graphify-rs. |
| Watch mode, git hooks, reports, wiki and other export formats | `graphify/watch.py:5183`, `graphify/hooks.py`, `graphify/report.py`, `graphify/wiki.py` | deferred | Not required for the spike. |
| Reading or writing Python Graphify's own cache and manifest | `graphify/cache.py:1426-1472`, `graphify/detect.py:2885-2972` | out of scope | Rust uses its own versioned cache directory under `graphify-out/` and does not consume Python cache files. |
| License and attribution | `NOTICE`, `LICENSE`, `LICENSE-MIT` | parity | Preserve `NOTICE`, the Apache-2.0 license and `LICENSE-MIT`; record the upstream commit and a mapping from ported Rust files to their Python sources in the README. |
| CI and branch protection | `graphify-rs` `.github/workflows/ci.yml` and `.gitea/workflows/ci.yml`; runner label `macos-arm64` from Shrike | parity | GitHub Actions and Gitea Actions run fmt, clippy `-D warnings`, tests and invariants; all jobs are required on `main` from the first PR. |

| Set-based parity and expanded query checks | `graphify/ids.py:65-254`, `graphify/cli.py:3360-3486` | parity | Gate 1b: node-ID Jaccard ≥ 98%; EXTRACTED edge precision and recall ≥ 98%. Gate 2: additional Swift, TypeScript, Python and 20 seeded random `explain` queries. |
## Gates

### Reference corpus

- The primary Gate 1 and Gate 1b reference is a fresh Python run on only the five in-scope languages: Rust, Swift, TypeScript/TSX, Python and Blood. Blood was added by the owner for U5; it adds 0 files on Shrike, so the U4 numbers remain unchanged.
- The restricted corpus contains the same 1,764 source files discovered by Python in Shrike `8017222c`, and **must also keep** `Cargo.toml`, `tsconfig.json` and `package.json` files as resolution configuration. Keep other required resolver configuration as well if discovery shows it affects resolution.
- In U4, generate a reference corpus manifest listing those 1,764 source files and the retained configuration files, with their contents hashed. Record the manifest path and its SHA-256. Sort repo-relative POSIX paths bytewise before hashing. Use the same manifest for both implementations.
- U0 preliminary restricted run (Python `extract()` on the 1,764 source files in `/tmp/shr`, then `build_from_json()`) produced 30,156 nodes, 85,834 EXTRACTED edges and 6,400 INFERRED edges. U4 must regenerate the primary reference on Mac Studio with the configuration files retained.

### Baselines and the 30,918 / 30,919 difference

There are two full-corpus Python figures:

| Graph | Nodes | EXTRACTED | INFERRED |
|---|---:|---:|---:|
| Recorded full build, 2026-12-29 | 30,918 | 86,718 | 6,458 |
| Saved graph in `/tmp/shr/graphify-out/graph.json`, after the subsequent incremental update | 30,919 | 86,718 | 6,458 |
| Preliminary restricted run, 2026-12-30 | 30,156 | 85,834 | 6,400 |

The recorded 30,918 comes from the original full build. The saved 30,919-node graph is the later incremental run written at about 22:34 on 2026-12-29. Only the saved graph was available for U0 analysis, so node-level comparisons below use its 30,919 nodes. The original graph was not saved, so the single extra node cannot be identified from these artifacts. U4 regenerates clean references and records which graph each number comes from.

### Cross-check between full and restricted Python graphs

Filter the saved full Python graph to nodes whose `source_file` belongs to one of the four languages, and compare with the restricted run:

- Both contain exactly the same 24,813 in-scope node IDs. Their `label`, `file_type`, `source_file` and `source_location` are identical.
- Edges between those in-scope nodes: the full graph has 65,455 EXTRACTED and 6,400 INFERRED; the restricted graph has 65,458 EXTRACTED and 6,400 INFERRED. The only EXTRACTED differences are three resolved imports in `crates/daemon/src/turn/profile.rs`, present in the restricted graph. In the saved incremental full graph, those import sites point to placeholder targets, which is consistent with incremental drift.
- INFERRED: 6,458 in the full graph and 6,400 in the restricted graph, a drop of 58. Of these, 27 belong to out-of-scope files and 31 are constructor references in in-scope files.
- Conclusion: restricting the input did not materially change in-scope resolution, but the two outputs are not byte-identical. Repeat this cross-check in U4 using two fresh full builds.

**Node residual, 762 versus 771.** 30,918 − 30,156 = 762 nodes fewer than the recorded full build. 30,919 − 30,156 = 763 nodes fewer than the saved graph. The saved full graph has 771 nodes whose `source_file` is outside the four languages:

- 759 of those 771 disappear in the restricted run.
- 12 remain because in-scope files still reference them. Eleven package nodes previously attributed to `package.json` files become nodes with an empty `source_file`; the twelfth remains as `playwright_core`.
- 4 additional nodes with an empty `source_file` disappear: external references only used by excluded files.
- Net change against the saved graph: 759 + 4 = 763. Against the recorded full build: 763 − 1 = 762.
- Therefore 771 − 762 = 9 = 12 retained − 4 additional removals + 1 baseline difference.

**EXTRACTED edge drop of 884.** The saved full graph has 86,718 EXTRACTED edges, of which 85,834 belong to in-scope files and 884 to out-of-scope files. The restricted graph has 85,834. All 884 out-of-scope EXTRACTED edges disappear. Three in-scope EXTRACTED edges to placeholders also disappear, and three resolved EXTRACTED edges appear at the same import sites, so the count on in-scope files stays 85,834. The net drop therefore equals 884.

### Gate 1: graph counts and node differences

- Node count and EXTRACTED edge count within ±2% of Python on Shrike `8017222c`, plus a top-20 node diff.
- Primary reference: Python on the restricted five-language corpus, as defined above.
- Secondary only: report the same comparison against Python's full, unrestricted baseline. The secondary comparison is not gated.
- Count nodes from `nodes`, and EXTRACTED edges from `links` where `confidence == "EXTRACTED"`, in the final written `graph.json`. Deviation = `(Rust - Python) / Python`.
- Top-20 node diff: match nodes by `id`. List missing nodes, extra nodes, and nodes whose `label`, `source_file`, `source_location` or `file_type` differ. Rank by the degree difference plus the number of differing incident edges, breaking ties by node ID. Include ID, source file, kind of difference, and Python/Rust degrees.
- Report INFERRED drift as a tracked, non-gated metric: counts, count deviation, set precision and recall against Python.

### Gate 1b: set-based parity

- Compare Rust with the primary restricted Python reference.
- Node-ID Jaccard ≥ 98%, where Jaccard = |intersection| / |union|.
- EXTRACTED edges, compared as sets of `(source, target, relation)`: precision ≥ 98% and recall ≥ 98%. Precision = matching Rust edges / Rust edges; recall = matching edges / Python edges.
- Include the top-20 node diff.

### Gate 2: Python compatibility

- Python `graphify explain "crates/daemon/src/turn/profile.rs::effective()"` on the Rust-generated graph.json gives the same 9 connections as the original. The required result is exactly 9 connections.
- Run the original Python CLI directly on the Rust output, before any Python post-processing. Compare direction, neighbor, relation, confidence and source location.
- The 9 connections are 6 EXTRACTED and 3 INFERRED. The INFERRED ones are `effective()` calling `domains_of()`, and two callers inside macro arguments: `other_providers_only_get_their_own_hosts()` and `network_that_is_off_or_already_proxied_stays_as_it_is()`.
- Add at least one `explain` query each for Swift, TypeScript and Python, plus 20 random `explain` queries sampled from the sorted primary-reference nodes with fixed seed `20261230`. Save the selected queries and report the exact-match rate.
- An exact match requires the same node identity and the same set of directed connections, including relation, confidence, confidence score and location. Ignore only the community display line and the order of equally sorted connections, unless the order differs for another reason.
- In U5, add a Blood `explain` query on a real Blood corpus, and record the corpus, its revision and the query in this document. The result must exactly match Python.
- The Python benchmark venv must install Graphify with the `[blood]` extra (`tree-sitter-blood` 0.1.4), so that the reference uses the AST extractor rather than the regex fallback. Verify that the sdist builds on macOS and that `tree_sitter_blood` imports successfully. If it does not, the Blood reference is invalid until fixed.
- Report INFERRED recall against Python. This is report-only.
- Also run at least one `graphify path` query on the same graph.

### Gate 3: performance

- Full build time, 1-file update time (target <1s, not a commitment) and max RSS for both implementations on Mac Studio.
- Use the same Shrike commit and separate output locations for both implementations.
- Run each measurement at least 5 times. Report median and p95 for each time, and report max RSS for full and incremental runs.
- Full build starts with an empty cache, cleared before every full run.
- For the 1-file update, edit `crates/sandbox/src/credentials/secrets.rs` (597 lines, the largest Rust file under `crates/**/src` at this commit). Alternate between the original content and the same small semantic edit so every run changes the content. Restore the original file afterward.
- Incremental runs start with a warm cache: perform a build first, then edit the file. Measured update time includes discovery, re-extraction, **full re-resolution** and writing `graph.json`.
- Report extract time and resolve time separately for both implementations, in addition to total wall time.
- Report Rust time and optional Python clustering/HTML time separately. Also report Python's full `graphify update` time, so the comparison shows both extraction-only and end-to-end costs.
- The U4 benchmark environment on Mac Studio is `~/Projects/graphify-bench/shrike-8017222c` and `~/Projects/graphify-bench/venv`. Delete both when the spike ends.

### Stop condition

- If U4 parity tuning takes more than 2 rounds and the difference is still greater than 2%, stop and report.

## Clustering decision

Rust emits every field that `graphify explain` and `graphify path` need, including the inferred edges required by Gate 2. Rust does not cluster and omits `community` and `community_name`.

Clustering, community labeling and `graph.html` remain in the original Python implementation and are explicitly out of scope for the rewrite. This optional step is `graphify cluster-only <dir>`, and its time is reported separately.

Verified on the box with a copy of the saved Shrike graph:

- Removing `community` and `community_name` left all 9 `explain` connections unchanged; only the `Community:` line became empty. `path` was unchanged.
- Keeping only node `id`, `label`, `file_type`, `source_file`, `source_location` and edge `source`, `target`, `relation`, `confidence`, `confidence_score`, `source_file`, `source_location` also preserved the same output for this query.
- Removing INFERRED edges reduced `explain` to 6 connections and changed the path to `domains_of()`.
- `graphify export html` on the saved 30,919-node incremental graph without clusters skipped writing `graph.html`. `graphify cluster-only` then produced clusters and `graph.html`, preserving all 30,919 nodes and 93,176 edges.

## Caching design for Rust

Cache each file's raw extraction (nodes, edges and unresolved calls) under `graphify-out/cache/graphify-rs/<version>/`, keyed by relative path, language and SHA-256 of the file bytes. Include the extractor and grammar versions in the cache namespace. Re-resolve the combined cached and fresh results across files, because adding or deleting another file can change existing edges. This differs from Python, which bypasses its AST cache for TypeScript (`graphify/extractors/models.py:11`, `graphify/extract.py:14589-14597`).
