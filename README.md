# graphify-rs

Rust code-extraction core for Graphify. It emits a Graphify-compatible `graphify-out/graph.json`.

## Usage

```sh
cargo run -- extract <dir> [--out <output_dir>] [--experimental-ts]
cargo run -- update <dir> [--out <output_dir>] [--experimental-ts]
```

This writes `<dir>/graphify-out/graph.json`, or `<output_dir>/graph.json` with `--out`, and prints its
path. Rust, Python, Swift, and Blood files are extracted, with cross-file resolution for imports and calls. `Cargo.toml` manifests emit `pkg_<name>` package nodes and `depends_on` edges, matching upstream Graphify. The planned scope is in [docs/00-parity-matrix.md](docs/00-parity-matrix.md). A source
file that cannot be read as UTF-8 is skipped with a warning. Invalid arguments or a missing directory
print a usage message and exit with a nonzero code.

## Phase timing

Set `GRAPHIFY_PHASE` to any value to print extract and resolve totals on stderr. This works in debug
and release builds and does not change `graph.json`.

```sh
GRAPHIFY_PHASE=1 cargo run --release -- extract <dir>
```

The totals use this format, in seconds with three decimal places:

```
extract 0.511
resolve 0.198
```

The same run also prints per-pass lines of the form `phase <name> <seconds> ops <n> rebuilds <n>`.
`extract` is per-file extraction, including cache hits, and `resolve` is the cross-file resolution pass.
Build time is reported separately as `phase build`.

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

CI runs on GitHub Actions and Gitea Actions: fmt, clippy, test, and invariants.


## Port mapping

Each Rust module or file maps to the upstream Python source it ports.

| Rust file | Upstream source |
|---|---|
| `crates/graphify-rs/src/blood/calls.rs` | `graphify/extractors/blood_ts.py:497-545` |
| `crates/graphify-rs/src/blood/items.rs` | `graphify/extractors/blood_ts.py:342-494` |
| `crates/graphify-rs/src/blood/manifest.rs` | `graphify/extractors/blood.py:541-568` |
| `crates/graphify-rs/src/blood/mod.rs` | `graphify/extractors/blood_ts.py:253-549` |
| `crates/graphify-rs/src/blood/names.rs` | `graphify/extractors/blood.py:56-79 and graphify/extractors/blood.py:245-252` |
| `crates/graphify-rs/src/blood/syntax.rs` | `graphify/extractors/blood_ts.py:90-230` |
| `crates/graphify-rs/src/build.rs` | `graphify/build.py:262-587 and graphify/build.py:1101-1413` |
| `crates/graphify-rs/src/builtins.rs` | `graphify/extractors/base.py:62-100` |
| `crates/graphify-rs/src/cache/mod.rs` | `graphify/cache.py:609-731 and graphify/cache.py:1494-1608` |
| `crates/graphify-rs/src/cache/record.rs` | `graphify/cache.py:609-731 (cache record encoding)` |
| `crates/graphify-rs/src/cargo.rs` | `graphify/manifest_ingest.py:73-141 and graphify/manifest_ingest.py:230-260` |
| `crates/graphify-rs/src/discover.rs` | `graphify/detect.py:2224-2644 and graphify/detect.py:553-560` |
| `crates/graphify-rs/src/extract.rs` | `graphify/extract.py:13866-13936` |
| `crates/graphify-rs/src/grammars.rs` | `tree-sitter language bindings used by graphify extractors` |
| `crates/graphify-rs/src/graph.rs` | `graphify/export.py:658-710 and graphify/paths.py:195-250` |
| `crates/graphify-rs/src/ids.rs` | `graphify/ids.py:65-254 and graphify/export.py:149-155` |
| `crates/graphify-rs/src/lib.rs` | `graphify/extract.py:14108-14647` |
| `crates/graphify-rs/src/main.rs` | `graphify/cli.py extract and update entry points` |
| `crates/graphify-rs/src/python/calls.rs` | `graphify/extractors/engine.py:15246-15297 and graphify/extractors/engine.py:16690-17452` |
| `crates/graphify-rs/src/python/definitions.rs` | `graphify/extractors/engine.py:4280-4418, graphify/extractors/engine.py:5217-5247 and graphify/extractors/engine.py:18450-18469` |
| `crates/graphify-rs/src/python/facts.rs` | `graphify/extractors/engine.py Python fact records` |
| `crates/graphify-rs/src/python/ids.rs` | `graphify/extractors/engine.py:2079-2187` |
| `crates/graphify-rs/src/python/imports.rs` | `graphify/extract.py:923-1173` |
| `crates/graphify-rs/src/python/indirect.rs` | `graphify/extractors/engine.py:15586-15857 and graphify/extractors/engine.py:17617-17857 and graphify/extractors/engine.py:18132-18163` |
| `crates/graphify-rs/src/python/items.rs` | `graphify/extractors/engine.py:12264-12488, graphify/extractors/engine.py:14028-14368 and graphify/extractors/engine.py:8543-8610 and graphify/extractors/engine.py:15054-15128` |
| `crates/graphify-rs/src/python/mod.rs` | `graphify/extract.py:1598-1610, graphify/extract.py:2500-2508 and graphify/extractors/engine.py:11558-12063` |
| `crates/graphify-rs/src/python/modules.rs` | `graphify/extractors/resolution.py:3725-3764 and graphify/extractors/resolution.py:3894-3966 and graphify/extract.py:949-964` |
| `crates/graphify-rs/src/python/names.rs` | `graphify/extractors/engine.py:73-129 and graphify/extractors/base.py:113-140 and graphify/extractors/resolution.py:3817-3868` |
| `crates/graphify-rs/src/python/properties.rs` | `graphify/extractors/engine.py:5267-5330` |
| `crates/graphify-rs/src/python/rationale.rs` | `graphify/extract.py:2021-2222` |
| `crates/graphify-rs/src/python/receiver.rs` | `graphify/extractors/engine.py:4983-5215` |
| `crates/graphify-rs/src/python/scope.rs` | `graphify/extractors/python_scope.py:7-38 and graphify/extractors/engine.py:4421-4514 and graphify/extractors/engine.py:4796-4980` |
| `crates/graphify-rs/src/python/shadow.rs` | `graphify/extractors/python_scope.py:41-98, graphify/extractors/engine.py:4517-4561, graphify/extractors/engine.py:4761-4793 and graphify/extractors/engine.py:15660-15747` |
| `crates/graphify-rs/src/python/types.rs` | `graphify/extractors/engine.py:131-300` |
| `crates/graphify-rs/src/python/typing.rs` | `graphify/extractors/engine.py:5352-5396 and graphify/extractors/engine.py:10437-10613` |
| `crates/graphify-rs/src/python/unresolved.rs` | `graphify/extractors/resolution.py:4250-4292 and graphify/extractors/resolution.py:4340-4357` |
| `crates/graphify-rs/src/python/use_facts.rs` | `graphify/extractors/resolution.py:4870-5071` |
| `crates/graphify-rs/src/resolve/associated.rs` | `graphify/extract.py:11311-11547` |
| `crates/graphify-rs/src/resolve/blood_collapse.rs` | `graphify/build.py:2448-2600` |
| `crates/graphify-rs/src/resolve/blood_dispatch.rs` | `graphify/blood_dispatch.py:34-130` |
| `crates/graphify-rs/src/resolve/blood_ids.rs` | `graphify/extract.py:14996-15045` |
| `crates/graphify-rs/src/resolve/calls.rs` | `graphify/extract.py:15804-16150 and graphify/extract.py:16290-16505` |
| `crates/graphify-rs/src/resolve/collisions.rs` | `graphify/extractors/resolution.py:1207-1436` |
| `crates/graphify-rs/src/resolve/crates.rs` | `graphify/extract.py:5494-5528, graphify/symbol_resolution.py:338-354 and graphify/cargo_introspect.py:30-50` |
| `crates/graphify-rs/src/resolve/members.rs` | `graphify/extract.py:11135-11285` |
| `crates/graphify-rs/src/resolve/mod.rs` | `graphify/extract.py:15595-15695 and graphify/extract.py:16565-16586` |
| `crates/graphify-rs/src/resolve/modules.rs` | `graphify/extract.py:5530-5777` |
| `crates/graphify-rs/src/resolve/paths.rs` | `graphify/paths.py path helpers used by resolvers` |
| `crates/graphify-rs/src/resolve/proximity.rs` | `graphify/paths.py:349-544` |
| `crates/graphify-rs/src/resolve/py_calls.rs` | `graphify/symbol_resolution.py:148-335 and graphify/extract.py:14324-14391` |
| `crates/graphify-rs/src/resolve/py_collapse.rs` | `graphify/build.py:246-264 and graphify/build.py:2516-2600` |
| `crates/graphify-rs/src/resolve/py_imports.rs` | `graphify/extract.py:368-532, graphify/extract.py:552-748 and graphify/extractors/resolution.py:1851-2029 and graphify/extract.py:15653-15664` |
| `crates/graphify-rs/src/resolve/py_members.rs` | `graphify/extract.py:6908-7466` |
| `crates/graphify-rs/src/resolve/py_uses.rs` | `graphify/extractors/resolution.py:4870-5071` |
| `crates/graphify-rs/src/resolve/python.rs` | `graphify/extract.py:14962-14973, graphify/extract.py:15586-15591 and graphify/extract.py:16817-16824 and graphify/extractors/resolution.py:4740-4772` |
| `crates/graphify-rs/src/resolve/scope.rs` | `graphify/symbol_resolution.py:357-421 and graphify/extract.py:11288-11308` |
| `crates/graphify-rs/src/resolve/stubs.rs` | `graphify/extract.py:5459-5528, graphify/extract.py:5779-6113 and graphify/extract.py:15672-15693` |
| `crates/graphify-rs/src/resolve/swift_dispatch.rs` | `graphify/swift_dispatch.py:1-46 and graphify/interface_dispatch.py:40-200` |
| `crates/graphify-rs/src/resolve/swift_members.rs` | `graphify/extract.py:6636-6859 and graphify/extract.py:16438-16439` |
| `crates/graphify-rs/src/resolve/swift_merge.rs` | `graphify/extract.py:6151-6249` |
| `crates/graphify-rs/src/resolve/swift_scope.rs` | `graphify/extract.py:6661-6742 and graphify/extract.py:6743-6791` |
| `crates/graphify-rs/src/resolve/ts_bind.rs` | `graphify/extractors/resolution.py:2896-2940 and graphify/extractors/resolution.py:3380-3463` |
| `crates/graphify-rs/src/resolve/ts_call_index.rs` | `graphify/extractors/resolution.py TypeScript call indexes` |
| `crates/graphify-rs/src/resolve/ts_calls.rs` | `graphify/extract.py:15779-15820 and graphify/extract.py:16425-16468` |
| `crates/graphify-rs/src/resolve/ts_collapse.rs` | `graphify/build.py:246-264 and graphify/build.py:2516-2600` |
| `crates/graphify-rs/src/resolve/ts_exports.rs` | `graphify/extractors/resolution.py:2368-2433 and graphify/extractors/resolution.py:3380-3463` |
| `crates/graphify-rs/src/resolve/ts_imports.rs` | `graphify/extractors/resolution.py:2000-2030, graphify/extractors/resolution.py:2368-2433 and graphify/extractors/resolution.py:2896-2940 and graphify/extractors/resolution.py:3380-3463` |
| `crates/graphify-rs/src/resolve/ts_index.rs` | `graphify/extractors/resolution.py TypeScript file indexes` |
| `crates/graphify-rs/src/resolve/ts_lookup.rs` | `graphify/extractors/resolution.py TypeScript symbol lookup` |
| `crates/graphify-rs/src/resolve/ts_members.rs` | `graphify/extract.py:7501-7600 and graphify/extract.py:7660-7750` |
| `crates/graphify-rs/src/resolve/ts_ops.rs` | graphify-rs timing for resolve passes (`GRAPHIFY_PHASE`) |
| `crates/graphify-rs/src/resolve/ts_parse.rs` | `graphify/extractors/resolution.py:2435-2525 and graphify/extractors/resolution.py:2614-2658` |
| `crates/graphify-rs/src/resolve/ts_reexport.rs` | `graphify/extractors/resolution.py:1851-1892` |
| `crates/graphify-rs/src/resolve/ts_resolve_index.rs` | `graphify/extractors/resolution.py TypeScript resolve indexes` |
| `crates/graphify-rs/src/resolve/typescript.rs` | `graphify/extract.py:14966-14979 and graphify/extractors/resolution.py:4740-4772` |
| `crates/graphify-rs/src/rust/calls.rs` | `graphify/extractors/rust.py:1110-1138 and graphify/extractors/rust.py:1208-1464` |
| `crates/graphify-rs/src/rust/census.rs` | `graphify/extractors/rust.py:437-478 and graphify/extractors/rust.py:510-645` |
| `crates/graphify-rs/src/rust/items.rs` | `graphify/extractors/rust.py:680-1023` |
| `crates/graphify-rs/src/rust/macros.rs` | `graphify/extractors/rust.py:299-329` |
| `crates/graphify-rs/src/rust/mod.rs` | `graphify/extractors/rust.py:418-1477` |
| `crates/graphify-rs/src/rust/names.rs` | `graphify/extractors/rust.py:31-53 and graphify/extractors/rust.py:271-296` |
| `crates/graphify-rs/src/rust/receiver.rs` | `graphify/extractors/rust.py:1140-1206 and graphify/extractors/rust.py:1284-1368` |
| `crates/graphify-rs/src/rust/syntax.rs` | `graphify/extractors/rust.py:332-380` |
| `crates/graphify-rs/src/rust/types.rs` | `graphify/extractors/rust.py:56-216 and graphify/extractors/rust.py:397-415` |
| `crates/graphify-rs/src/rust/uses.rs` | `graphify/extractors/rust.py:219-268 and graphify/extractors/rust.py:1025-1106` |
| `crates/graphify-rs/src/schema.rs` | `graphify/validate.py:4-7 and graphify/export.py:386-640` |
| `crates/graphify-rs/src/swift/calls.rs` | `graphify/extractors/engine.py:14540-14610 and graphify/extractors/engine.py:15680-15840` |
| `crates/graphify-rs/src/swift/items.rs` | `graphify/extract.py:1954-1980 and graphify/extractors/engine.py:12340-12640` |
| `crates/graphify-rs/src/swift/mod.rs` | `graphify/extract.py:1983-2006, graphify/extract.py:5239-5253 and graphify/extractors/engine.py:11558-12600` |
| `crates/graphify-rs/src/swift/types.rs` | `graphify/extractors/engine.py:3615-3806, graphify/extractors/engine.py:7074-7121 and graphify/extractors/engine.py:13757-13814` |
| `crates/graphify-rs/src/syntax.rs` | `tree-sitter helpers shared by the language extractors` |
| `crates/graphify-rs/src/typescript/assign.rs` | `graphify/extractors/engine.py:8623-8760` |
| `crates/graphify-rs/src/typescript/bindings.rs` | `graphify/extractors/engine.py TypeScript binding collection` |
| `crates/graphify-rs/src/typescript/call_help.rs` | `graphify/extractors/engine.py TypeScript call helpers` |
| `crates/graphify-rs/src/typescript/calls.rs` | `graphify/extractors/engine.py:16680-16820 and graphify/extract.py:16390-16470` |
| `crates/graphify-rs/src/typescript/cjs.rs` | `graphify/extractors/engine.py:8841-8946 and graphify/extractors/engine.py:9103-9145` |
| `crates/graphify-rs/src/typescript/config.rs` | `graphify/extractors/json_config.py:141-397` |
| `crates/graphify-rs/src/typescript/dynamic.rs` | `graphify/extractors/engine.py:6356-6427 and graphify/extract.py:2635-2776` |
| `crates/graphify-rs/src/typescript/imports.rs` | `graphify/extract.py:1176-1310` |
| `crates/graphify-rs/src/typescript/items.rs` | `graphify/extractors/engine.py:12263-12456 and graphify/extractors/engine.py:14090-14308` |
| `crates/graphify-rs/src/typescript/mod.rs` | `graphify/extract.py:1633-1679, graphify/extract.py:2592-2632 and graphify/extractors/engine.py:11558-11640` |
| `crates/graphify-rs/src/typescript/nested.rs` | `graphify/extractors/engine.py:8440-8470 and graphify/extractors/engine.py:9048-9065` |
| `crates/graphify-rs/src/typescript/paths.rs` | `graphify/extractors/resolution.py:56-125 and graphify/extractors/resolution.py:941-1044` |
| `crates/graphify-rs/src/typescript/props.rs` | `graphify/extractors/engine.py:2216-2222 and graphify/extractors/engine.py:2516-2526` |
| `crates/graphify-rs/src/typescript/rationale.rs` | `graphify/extract.py:2786-2886` |
| `crates/graphify-rs/src/typescript/receivers.rs` | `graphify/extractors/engine.py:7660-7756` |
| `crates/graphify-rs/src/typescript/require.rs` | `graphify/extractors/engine.py:9103-9145` |
| `crates/graphify-rs/src/typescript/shadow.rs` | `graphify/extractors/engine.py TypeScript shadowing` |
| `crates/graphify-rs/src/typescript/types.rs` | `graphify/extractors/resolution.py:2762-2894 and graphify/extractors/resolution.py:2941-2990` |
| `tree-sitter-blood/src/lib.rs` | `vendored tree-sitter-blood 0.1.4 grammar used by graphify/extractors/blood_ts.py` |
| `tree-sitter-blood/build.rs` | `vendored tree-sitter-blood 0.1.4 grammar build` |

## Upstream and attribution

graphify-rs is derived from Graphify:

- Repository: https://git.microai.club/taipm/graphify (mirror of Graphify-Labs/graphify)
- Tag: `v0.9.137`
- Commit: `1ecd1cd3829bd02332ef0f11e3ea66ded9602560`

Graphify is Copyright 2026 Safi Shamsi and the Graphify contributors, licensed under the Apache
License 2.0 ([LICENSE](LICENSE)). Portions contributed before the relicensing remain available under
the MIT License, retained in [LICENSE-MIT](LICENSE-MIT). See [NOTICE](NOTICE).
