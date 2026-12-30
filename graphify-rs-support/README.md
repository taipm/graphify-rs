# graphify-rs specification and parity harness

Support material for rewriting Graphify's code extraction in Rust. Reference: Graphify 0.9.137, commit `1ecd1cd3829bd02332ef0f11e3ea66ded9602560`.

| Path | Contents |
|---|---|
| [SPEC.md](SPEC.md) | Output schema, node IDs, edge confidence, language extraction, cross-file resolution, required post-processing |
| [BLOOD_CORPUS.md](BLOOD_CORPUS.md) | Pinned public Blood corpus, run measurements, and AST-path verification |
| `fixtures/` | Six fixtures: `rust`, `python`, `ts`, `swift`, `blood`, `ids` |
| `fixtures/<name>/graph.json` | **Canonical reference graph**, built without clustering |
| `fixtures/<name>/graph.raw.json` | Raw `graphify update --no-cluster` output, for diagnostics only |
| `fixtures/regenerate.sh` | Regenerates all fixtures; `--check` verifies saved graphs |
| `fixtures/<name>/regenerate.sh` | Wrapper that runs the shared regeneration script |
| `fixtures/canonicalize.py` | Converts a raw graph into the built graph without clustering |
| `parity/manifest.py` | Builds the hashed restricted input manifest; can materialize that corpus |
| `parity/shrike-8017222c.manifest.json` | Shrike manifest: 1,764 source files + 25 configuration files + 2 lock files |
| `parity/compare.py` | Gate 1 (counts within ±2%, top-20 differences) and Gate 1b (≥98% node Jaccard and EXTRACTED edge precision/recall) |
| `parity/queries.py` | Gate 2: original Python `explain` and `path` on both graphs |
| `parity/bench.sh` | Gate 3: full and one-file-update time and memory |
| `parity/mutate.py` | Creates a deterministic altered graph for negative self-tests |
| `parity/selftest/` | Recorded self-test reports (JSON and Markdown) |
| `parity/bench-out/bench.md`, `parity/bench-stage/bench.md` | Python benchmark results |
| `tools/` | Diagnostic scripts, including `blood_path_check.py` and `blood_cache_verify.py` |

Run commands below from this directory. Set `GRAPHIFY` to the executable of a Python 3.12 environment containing Graphify 0.9.137 and `tree-sitter-blood` 0.1.4, and `PY` to that environment's Python.

```bash
GRAPHIFY=graphify
PY=python3

fixtures/regenerate.sh "$GRAPHIFY" --check

$PY parity/manifest.py /path/to/corpus --out /tmp/manifest.json --materialize /tmp/restricted
(cd /tmp/restricted && "$GRAPHIFY" update . --no-cluster)
$PY fixtures/canonicalize.py /tmp/restricted/graphify-out/graph.json /tmp/reference.json /tmp/restricted

$PY parity/compare.py /tmp/reference.json /path/to/candidate.json --out-prefix /tmp/gate1
$PY parity/queries.py --graphify "$GRAPHIFY" /tmp/reference.json /path/to/candidate.json --out-prefix /tmp/gate2

bash parity/bench.sh --corpus /path/to/corpus --python-graphify "$GRAPHIFY" \
  --runs 5 --touch-file crates/sandbox/src/credentials/secrets.rs --out /tmp/bench
```

`compare.py` and `queries.py` exit with 0 on pass and 1 on failure. Use `--help` for all options.

## Self-tests on restricted Shrike `8017222c`

Reference: 30,305 nodes, 86,045 EXTRACTED edges, 6,400 INFERRED edges.

```bash
R=/tmp/shr-restricted/graphify-out/graph.json
$PY parity/compare.py "$R" "$R" --out-prefix parity/selftest/gate1_same
$PY parity/mutate.py "$R" /tmp/shr-mut.json --drop-extracted 0.03 --rename-ids 0.03 --seed 1
$PY parity/compare.py "$R" /tmp/shr-mut.json --out-prefix parity/selftest/gate1_mut
$PY parity/queries.py --graphify "$GRAPHIFY" "$R" "$R" --out-prefix parity/selftest/gate2_same
$PY parity/queries.py --graphify "$GRAPHIFY" "$R" /tmp/shr-mut.json --out-prefix parity/selftest/gate2_mut
```

| Candidate | EXTRACTED count deviation | Node Jaccard | Edge precision | Edge recall | Gate 1 / 1b | Gate 2 explain |
|---|---:|---:|---:|---:|---|---|
| Identical reference | 0% | 100% | 100% | 100% | PASS, exit 0 | PASS, 25/25, path PASS |
| Drop 2,581 EXTRACTED edges (3%); rename 909 IDs (3%) | −3.000% | 94.176% | 94.523% | 91.688% | FAIL, exit 1 | FAIL, 17/25 (68%) |
| Drop 1,291 EXTRACTED edges (1.5%); rename 152 IDs (0.5%) | −1.500% | 99.002% | 99.289% | 97.799% | Gate 1 PASS, Gate 1b FAIL, exit 1 | not run |

INFERRED metrics are recorded in the same reports and do not affect pass/fail.

Fixture regeneration check: all six fixtures matched their saved `graph.json` and `graph.raw.json`.

## Python benchmark baseline

Full Shrike, Linux, 8 cores, 5 runs each:

| Mode | Median wall time | p95 wall time | Max RSS |
|---|---:|---:|---:|
| `update`, full build | 25.940 s | 27.180 s | 482.7 MiB |
| `update`, one-file update | 9.060 s | 17.138 s | 870.9 MiB |
| `extract --code-only --no-cluster`, full | 17.990 s | 18.178 s | 244.8 MiB |
| `extract --code-only --no-cluster`, one-file update | 21.500 s | 21.908 s | 230.7 MiB |

## Compatibility notes

- The harness has no fixed corpus or executable paths and targets Python 3.12 on Linux and macOS. It was executed on Linux only.
- Benchmark directories also contain working copies (`work-python/`, about 110 MB each), which are not deliverables.
- Each fixture retains an older `graph.golden.json`, identical in content to `graph.json`, and an old generated `graphify-out/`. Use `graph.json`; regeneration excludes both legacy items.
- Corpus clones under `blood/` are input data and can be recreated from the commits in BLOOD_CORPUS.md.
