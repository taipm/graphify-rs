# Blood corpus

Public Blood corpus for testing the tree-sitter AST extraction path.

| Item | Value |
|---|---|
| Repository | https://github.com/anomalyco/blood |
| Commit | `c62c3ca2f03f6e3f3863a8bc4bb906ecd0abfc32` (branch `dev`, 2026-12-30 07:14:44 UTC+7) |
| Pinned URL | https://github.com/anomalyco/blood/tree/c62c3ca2f03f6e3f3863a8bc4bb906ecd0abfc32 |
| License | MIT, Copyright (c) 2026 Anomaly |
| Local copy | `blood/anomalyco_blood/` |
| `.blood` files | 6,771 tracked files |
| Lines in `.blood` files | 4,732,736 newline characters (`wc -l`); 4,733,096 physical lines including unterminated final lines; 4,430,547 nonblank physical lines |
| Graphify detection | 6,757 `.blood` files out of 6,771; the other 14 are excluded by Graphify's detection rules |
| Manifests | 202 `package.blood` + 11 `workspace.blood` = 213 |

## Python Graphify run

Graphify 0.9.137, commit `1ecd1cd3829bd02332ef0f11e3ea66ded9602560`, with `tree-sitter-blood` 0.1.4. Command: default `graphify update .` on the whole repository, starting without `graphify-out`. The repository also contains other languages, so graph totals include those files.

| Metric | Result |
|---|---:|
| Nodes | 293,434 |
| Edges | 939,222 |
| EXTRACTED edges | 573,731 |
| INFERRED 0.85 | 216,918 |
| INFERRED 0.55 | 148,327 |
| INFERRED 0.95 | 246 |
| Wall time | 4:46.20 |
| Maximum RSS | 3,839,812 KiB (3.66 GiB, about 3.8 GB) |
| Exit status | 0 |

The full corpus run was a single run, not a five-run benchmark. Its generated graph is no longer on disk; the timing and the recorded counts above remain.

## Evidence that the AST path was used

Dispatch in `graphify/extractors/blood_ts.py:552`: Graphify uses `extract_blood_ast` when `tree-sitter-blood` is installed and silently falls back to regex otherwise. Files with a top-level manifest construct (`package.blood`, `workspace.blood`, migrations) are intentionally sent to the regex extractor (`blood_ts.py:332-340`).

Both extractors emit the same schema, so a cache-hit log line alone does not identify the extractor.

1. **Instrumented extraction with an empty cache:** a separate diagnostic pass over all detected Blood files recorded `ast_ok=6757`, `ast_none=0`, `ast_exc=0`, and `regex=213`. The 213 regex calls were the intentional manifest extractions; no other file fell back.
2. **Content check of the remaining cache:** `tools/blood_cache_verify.py` loaded the existing cache and independently recomputed both extractors for 1,000 randomly sampled detected Blood files (seed 20261230):
   - 975 files dispatched to AST; 25 were manifests.
   - **799** cached entries matched the AST output and differed from the regex output.
   - **201** cached entries matched outputs on which AST and regex agree.
   - **0** cache misses, **0** entries matching only regex, **0** entries matching neither.
   - Saved output: `tools/blood_cache_verify_result.txt`.
3. **Cache namespace:** the cache is under `graphify-out/cache/ast/v0.9.137-s72-g5f69d6f138cf/`. The `g...` component fingerprints installed tree-sitter packages, including grammar versions (`graphify/cache.py:52-83`, `1451`).
4. **Fixtures:** `fixtures/regenerate.sh` makes the regex extractor raise an error and requires `tree-sitter-blood` 0.1.4. The two Blood fixture files pass.

Limitation: the original timed run did not itself record extractor call counts. The original cache was later replaced by the diagnostic extraction. The current remaining cache is from that subsequent empty-cache diagnostic pass. The interrupted later graph rebuild reported `AST cache: 6757/7345 files served from cache (91%)`; those 6,757 cached files correspond to the diagnostic AST extraction above.

```bash
# Read-only cache verification; does not rebuild the corpus graph
python tools/blood_cache_verify.py blood/anomalyco_blood 1000

# Full instrumented extraction: run only where no graphify-out cache exists,
# or the script will report cache hits rather than extractor calls.
python tools/blood_path_check.py <fresh-corpus-dir>
```

## Other corpora

- Smaller runtime corpus: https://github.com/anomalyco/bloodshot, v0.1.1, commit `ff7732d4d40683674059ffa9d87e336167136947`, MIT. Diagnostic extraction: 876 files through AST, 13 manifest files through regex, 18,069 nodes, 52,031 edges.
- Grammar: https://github.com/Graphify-Labs/tree-sitter-blood, commit `430773eeb0d966e373eeaba82ef912e54d2fd001`, MIT, local copy `blood/Graphify-Labs_tree-sitter-blood/`. It contains no `.blood` files, so it is not a corpus.

## Reproduce

```bash
git clone https://github.com/anomalyco/blood.git blood-corpus
cd blood-corpus
git checkout c62c3ca2f03f6e3f3863a8bc4bb906ecd0abfc32
graphify update .
```

Allow about 5 minutes and at least 4 GB of memory for the extraction, based on the measured run.
