# graphify-rs

Rust code-extraction core for Graphify. It emits a Graphify-compatible `graphify-out/graph.json`.

## Usage

```sh
cargo run -- extract <dir> [--out <output_dir>]
```

This writes `<dir>/graphify-out/graph.json`, or `<output_dir>/graph.json` with `--out`, and prints its
path. Rust files are fully extracted, with cross-file and cross-crate resolution; Python files are still
one node each. The planned scope is in [docs/00-parity-matrix.md](docs/00-parity-matrix.md). A source
file that cannot be read as UTF-8 is skipped with a warning. Invalid arguments or a missing directory
print a usage message and exit with a nonzero code.

`just` runs formatting, clippy, tests and `scripts/check-invariants.sh`.

## Upstream and attribution

graphify-rs is derived from Graphify:

- Repository: https://git.microai.club/taipm/graphify (mirror of Graphify-Labs/graphify)
- Tag: `v0.9.137`
- Commit: `1ecd1cd3829bd02332ef0f11e3ea66ded9602560`

Graphify is Copyright 2026 Safi Shamsi and the Graphify contributors, licensed under the Apache
License 2.0 ([LICENSE](LICENSE)). Portions contributed before the relicensing remain available under
the MIT License, retained in [LICENSE-MIT](LICENSE-MIT). See [NOTICE](NOTICE).
