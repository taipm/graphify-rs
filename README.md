# graphify-rs

Rust code-extraction core for Graphify. It emits a Graphify-compatible `graphify-out/graph.json`.

## Usage

```sh
cargo run -- extract <dir> [--out <output_dir>] [--experimental-ts]
cargo run -- update <dir> [--out <output_dir>] [--experimental-ts]
```

This writes `<dir>/graphify-out/graph.json`, or `<output_dir>/graph.json` with `--out`, and prints its
path. Rust, Python, Swift, and Blood files are extracted, with cross-file resolution for imports and calls. The planned scope is in [docs/00-parity-matrix.md](docs/00-parity-matrix.md). A source
file that cannot be read as UTF-8 is skipped with a warning. Invalid arguments or a missing directory
print a usage message and exit with a nonzero code.

## TypeScript and JavaScript beta

TypeScript and JavaScript extraction is beta and off by default. Pass `--experimental-ts` to `extract` or `update`, or set `GRAPHIFY_RS_EXPERIMENTAL_TS=1`. With the flag off, discovery skips `.ts`, `.tsx`, `.mts`, `.cts`, `.js`, `.jsx`, `.mjs`, `.cjs`, `package.json`, `tsconfig.json`, `tsconfig.*.json`, and `jsconfig.json`. The extraction cache keeps the two modes in separate namespaces.

Known gaps while the flag is experimental:

- Desktop holdout extracted recall is 97.633%, and inferred recall is 66.7%.
- 308 calls and 213 `indirect_call` edges are still missing on that holdout.
- A re-export of a JSON default import is not emitted yet.
- The jsonl corpus has an extra `.on()` edge.
- Mixed-repo extraction on Spacedrive is about 1.51x the flag-off wall time.

Turn the flag on by default only after holdout parity is at least 98/98/98 with inferred recall at least 85%, and mixed-repo extraction stays under 5 seconds with margin.

`just` runs formatting, clippy, tests and `scripts/check-invariants.sh`.

## Upstream and attribution

graphify-rs is derived from Graphify:

- Repository: https://git.microai.club/taipm/graphify (mirror of Graphify-Labs/graphify)
- Tag: `v0.9.137`
- Commit: `1ecd1cd3829bd02332ef0f11e3ea66ded9602560`

Graphify is Copyright 2026 Safi Shamsi and the Graphify contributors, licensed under the Apache
License 2.0 ([LICENSE](LICENSE)). Portions contributed before the relicensing remain available under
the MIT License, retained in [LICENSE-MIT](LICENSE-MIT). See [NOTICE](NOTICE).
