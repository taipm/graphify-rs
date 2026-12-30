# graphify-rs extraction specification

Pinned reference: Graphify **0.9.137**, commit `1ecd1cd3829bd02332ef0f11e3ea66ded9602560` (Apache-2.0), read-only at `/workspace/graphify-upstream`. Citations are relative to `graphify/` in that tree. Languages: Rust, Swift, TypeScript/TSX, Python, Blood. Rust replaces only code extraction; the original Python `graphify explain`, `path`, and `cluster-only` must read its `graph.json`.

Golden graphs: `fixtures/{rust,python,ts,swift,blood,ids}/graph.json`.

## 1. Reference output and input corpus

The reference is the **built** graph. `graphify update <dir> --no-cluster` writes raw merged extraction and is not the golden output.

| Full Shrike `8017222c` | Nodes | Edges | Notes |
|---|---:|---:|---|
| `graphify update <dir> --no-cluster` | 30,918 | 94,292 | Parallel edges, `multigraph: true`, no schema metadata, most `confidence_score` missing |
| Default `graphify update <dir>` | 30,918 | 93,176 | 86,718 EXTRACTED + 6,458 INFERRED; 646 communities |
| Raw → `build_from_json()` → `to_json(G, {}, path, force=True)` | 30,918 | 93,176 | Same node IDs and `(source,target,relation)` edges as default, no clustering |

`fixtures/canonicalize.py` implements the third route. In that comparison 776 edges differed in location/provenance fields; identity sets matched. `graphify extract . --code-only` gave yet another graph (30,580 nodes on Shrike). Python incremental updates drift slightly from clean builds, so compare against clean builds.

Primary input: files of the five languages found by `detect()` (`detect.py:2224-2644`), plus `Cargo.toml`, `tsconfig.json`, `package.json`, and any `pnpm-lock.yaml` recorded as a resolution input (`parity/manifest.py`). Configuration files both affect resolution and produce nodes: 158 nodes in restricted Shrike (96 `package.json`, 43 `tsconfig.json`, 19 `Cargo.toml`). Restricted Shrike has 30,305 nodes, 86,045 EXTRACTED edges, and 6,400 INFERRED edges. Its node-ID Jaccard against the unrestricted full graph is only 97.768%, which is why both implementations must use the same restricted manifest.

## 2. graph.json schema

```json
{"directed": false, "multigraph": false, "graph": {"schema_version": 1, "graphify_version": "0.9.137"}, "nodes": [], "links": [], "hyperedges": []}
```

- Write UTF-8. The final edge array is named **`links`**; per-file extractors use `edges`, and `build_from_json` accepts either (`build.py:1816-1836`).
- The graph is stored as undirected, but each link keeps its semantic direction in `source` → `target`.
- `built_at_commit` is an optional top-level field added when the output is inside a Git repository (`export.py:630-632`). Serializer: `export.py:386-640`.

### Nodes

Required fields: `id`, `label`, `file_type`, `source_file`. Allowed `file_type`: `code`, `document`, `paper`, `image`, `rationale`, `concept` (`validate.py:4-7`).

```json
{"id":"crates_shrike_net_proto_src_notify_effective","label":"effective()","_origin":"ast","file_type":"code","norm_label":"effective()","source_file":"crates/shrike-net-proto/src/notify.rs","source_location":"L55"}
```

| Field | Type / meaning |
|---|---|
| `id` | Unique string, section 3 |
| `label` | File: basename with extension. If basenames collide, the shortest unique trailing path suffix (`build.py:1084-1168`). Free function: `name()`. Method: `.name()`. Type, constant, variant: bare name |
| `file_type` | `code` for files and symbols; `concept` for external stubs; `rationale` for documentation. Restricted Shrike: 29,279 / 1,012 / 14 |
| `source_file` | POSIX path relative to scan root; empty string for external stubs |
| `source_location` | 1-based line string `L<n>`; file nodes use `L1` |
| `norm_label` | Lowercased label with punctuation preserved, e.g. `BrowserSession` → `browsersession`, `effective()` → `effective()` |
| `_origin` | `ast` for extracted code |
| `_callable`, `_callable_class` | Optional booleans; gate indirect-call targets |
| `external`, `type` | External stub: `external: true`, `type: "external"`, `file_type: "concept"`. Module anchor: `type: "module"` |
| `metadata` | Optional object, e.g. `{"kind":"ts_scoped_callable"}` |
| `_rust_ret`, `_rust_declaration_count`, `_ts_*` | Language-specific data used by resolution and incremental updates |
| `community`, `community_name` | Added by clustering. Unclustered Python export writes `community: null` |

### Edges

Required: `source`, `target`, `relation`, `confidence`, `source_file` (`validate.py:7`). Normal edges also carry `_origin: "ast"`, `confidence_score` (float), `source_location` (`L<n>`), and `weight` (usually `1.0`).

Optional fields and their counts in restricted Shrike: `context` 69,696 (call, import, parameter_type, return_type, field, generic_arg, constructor, argument, macro_argument_call, …), `_rust_use_module_path` 10,421, `also_seen` 3,018, `type_only` 948, `metadata` 65, `reverse_call` 27, `reverse_import` 11, `deferred` 2. `also_seen` is a list of additional sites, each with `confidence`, `source_file`, `source_location`, and optionally `confidence_score`.

## 3. Node IDs

### 3.1 Base algorithm (`ids.py:65-114`, `221-254`)

```text
normalize_id(s):
    if s is ASCII:
        cur = ASCII lowercase(s)
    else:
        cur = s
        repeat at most 6 times:
            next = NFKC(full_unicode_casefold(cur))
            if next == cur: break
            cur = next
    replace every run of non-word characters in cur with "_"
    collapse runs of "_" into a single "_"
    return cur with leading and trailing "_" removed

make_id(parts...):
    kept = [p with leading/trailing "_" and "." removed, for p in parts if p != ""]
    return normalize_id(join(kept, "_"))

file_stem(relative_path):
    return POSIX path with only the last suffix removed ("" if path has no name)

file_id   = make_id(file_stem(relative_path))             # extract.py:287-294
symbol_id = make_id(file_stem(relative_path), name)
method_id = make_id(owner_id, method_name)
decl_salt(name) = sha1(UTF-8(name)).hex()[0:12]           # ids.py:117-121
```

- Use every segment of the relative path. Some upstream comments describe an older `{parent}_{stem}` form; the code uses the full path (`ids.py:231-246`).
- Never persist the absolute scan root. Python initially creates absolute-path IDs and remaps them (`extract.py:14995-15345`); Rust can generate relative IDs directly.
- Python's Unicode `\w` is letters, numbers, and underscore. Combining marks are separators. Full case folding differs from lowercase: `ß` → `ss`; `İ` → `i` + U+0307, and the combining mark then becomes `_`.
- SHA-1 is used only as a deterministic salt.

### 3.2 Collisions within a file

**Rust file-level items** (`extractors/rust.py:594-610`): pre-scan names grouped by plain ID.
```text
if two or more distinct names share a plain ID:
    if exactly one of those names is a declared type:
        that type keeps the plain ID
        each other name gets make_id(plain_id, sha1(name)[0:6])
    else:
        every name gets make_id(plain_id, sha1(name)[0:6])
repeated occurrences of the identical name share one node (e.g. #[cfg] twins)
pass the result through DeclIdRegistry
```
**Rust impl members** (`extractors/rust.py:619-627`): if distinct members of one type fold to the same ID, salt **all** of them with `sha1(name)[0:6]`.

**Generic `DeclIdRegistry`** (`ids.py:124-218`), used by the Python, TypeScript, and Swift extractor:
```text
first declaration keeps the plain ID
later declaration mapping to the same ID:
    same kind, same spelling or differing only by case  -> reuse ID
    different kind, identical spelling                  -> reuse ID (TS class Foo + namespace Foo)
    same kind, differs only in leading/trailing "_"     -> salt
    different kind and different spelling               -> salt (class Foo / function foo)
salted ID = make_id(nid, decl_salt(name))
if that ID is taken, append counter 2, 3, ... until free
```
The generic registry depends on declaration order; the Rust pre-scan does not. See the cited code for reserved file IDs and previously registered declarations.

**TypeScript** (`extractors/engine.py:8453-8466`): named local callables use `make_id(make_id(owner, name), decl_salt("typescript_local:" + name))`; returned callables use the prefix `typescript_returned:`.

### 3.3 Collisions across files (`extractors/resolution.py:1257-1436`)

```text
new_id = make_id(source_key_including_extension, old_id)
if new_id still collides:
    new_id = make_id(source_key_including_extension, old_id, sha1(source_key)[0:6])
rewrite edges and raw calls that refer to that file's node
```
Identical module anchors (`import CoreKit` in several Swift files) are exempt and merge into one shared node. In Shrike, Swift stubs for `String` are disambiguated this way, producing IDs such as `apps_ios_shrike_botinfosheet_swift_string`.

### 3.4 Worked examples: `fixtures/ids/`

| Source | Resulting ID |
|---|---|
| `src/collide.rs` | `src_collide` |
| `pub struct Ignore;` / `pub fn ignore()` | `src_collide_ignore` / `src_collide_ignore_8ccbde` |
| `fn e()` / `fn E()` | `src_collide_e_58e6b3` / `src_collide_e_e0184a` |
| `fn _save()` / `fn save()` | `src_collide_save_3be908` / `src_collide_save_13a4a1` |
| `impl Foo { fn dup(); fn Dup(); }` | `src_collide_foo_dup_7116ab` / `src_collide_foo_dup_8c7383` |
| `src/a.rs`, `src/sub/a.rs` | `src_a`, `src_sub_a`; labels `src/a.rs`, `sub/a.rs` |
| `src/İslem.rs` | `src_i_slem` |
| `fn Straße()` in `src/uni.rs` | `src_uni_strasse` |

## 4. Confidence

`confidence` ∈ {`EXTRACTED`, `INFERRED`, `AMBIGUOUS`}. No numeric threshold removes edges. Each resolver assigns a fixed score; inferred scores use the tiers 0.55, 0.65, 0.75, 0.85, 0.95 (`extract.py:16410-16416`).

| Case | Output |
|---|---|
| Structural edge, import, resolved local call | EXTRACTED 1.0 |
| Cross-file call supported by an import | EXTRACTED 1.0 |
| Cross-file call selected by name and proximity | INFERRED 0.85 |
| Callback / function passed as a value | `indirect_call`, INFERRED 0.85, even if imported |
| Rust call inside an allowed macro | INFERRED 0.85, `context: "macro_argument_call"` |
| Score absent at export | EXTRACTED 1.0, INFERRED 0.55, AMBIGUOUS 0.2 (`export.py:223`) |

Full Shrike: EXTRACTED 1.0 = 86,718; INFERRED 0.85 = 6,337; 0.55 = 97; 0.95 = 22; 0.75 = 2.

## 5. Per-language extraction

Shared relations: `contains` (container → declaration), `method` (type → method), `case_of` (enum → variant), `imports`, `imports_from`, `re_exports`, `calls`, `indirect_call`, `references`, `inherits`, `implements`, `dispatches_to`. Python, TypeScript, and Swift use the configuration-driven extractor `extractors/engine.py:11558` (`_extract_generic`). Counts below are from full Shrike, grouped by edge `source_file`.

### Rust — `extractors/rust.py:401-1477`
- `function_item` (690), trait `function_signature_item` (727), `macro_definition` (758) → callable nodes.
- `struct_item`, `enum_item`, `trait_item`, `union_item`, `type_item` → type nodes (781-929); enum variants → `case_of`. Associated type aliases in impls are skipped (778).
- `static_item`, `const_item` (930); `impl_item` → `method` and `implements` (962); `use_declaration` → mainly `imports_from` (1020).
- Calling a struct name can produce `references` with context `constructor`.
- Macro arguments: scan only `assert`, `assert_eq`, `assert_ne`, `debug_assert`, `debug_assert_eq`, `debug_assert_ne`, `dbg`, `eprint`, `eprintln`, `format`, `format_args`, `panic`, `print`, `println`, `todo`, `unimplemented`, `unreachable`, `vec`, `write`, `writeln`, `debug`, `error`, `info`, `trace`, `warn` (`rust.py:291-327`, used at 1197-1262). Only bare `f(...)` calls count, not method or scoped calls. Required example: `profile.rs::effective()` has two INFERRED callers through macro arguments.
- Shrike: references 18,426; calls 21,500 (16,086 EXTRACTED, 5,414 INFERRED); imports_from 18,028; contains 11,164; method 3,953; case_of 2,950; implements 107.

### Python — config `extract.py:1598-1610`, entry `2500`
- `class_definition`, `function_definition`, `call`.
- Imports (`extract.py:966-1173`): `import` and `from ... import`. Ambiguous Python imports are left dangling (`extract.py:368-532`). Imports under `TYPE_CHECKING` remain, marked `type_only`.
- Construction redirects the call to the constructor when one exists (`extract.py:14324-14391`).
- Shrike: calls 144; contains 67; imports 64; method 14; rationale_for 14; indirect_call 2; imports_from 2; inherits 1.

### TypeScript — config `extract.py:1633-1679`, entry `extract_js` at 2592
- Use separate TypeScript and TSX grammars. JSX opening and self-closing components are calls (`<Badge />` → `calls` → `Badge()`).
- Class-like: class, abstract class, interface, enum, type alias. Functions: declarations, generators, methods, signatures; named local and returned callables are also captured.
- Calls include `new_expression`. `import` and `export ... from` are handled by `_import_js` (`extract.py:1176`). `import type` edges are marked `type_only`. `package.json` and `tsconfig.json` also produce their own nodes.
- Shrike: calls 3,938 (3,601 EXTRACTED, 337 INFERRED); contains 3,062; imports 2,935; imports_from 2,500; method 1,193; indirect_call 438; references 247; plus re_exports, implements, cites, dynamic_import.

### Swift — config `extract.py:1983`, entry `5239`
- Classes, structs, and extensions use `class_declaration`; protocols use `protocol_declaration`. Functions include protocol requirements, init, deinit, subscript, and macros.
- `import CoreKit` → `imports` edge to a module anchor (`extract.py:1954-1980`).
- Merge cross-file extensions into the canonical type (`extract.py:6151-6249`).
- Conformers → `implements`; protocol requirements → `dispatches_to` unambiguous implementers (`swift_dispatch.py:40-46`).
- Shrike: references 527; calls 365 (280 EXTRACTED, 85 INFERRED); method 363; contains 86; imports 66; implements 59; case_of 18; inherits 12; dispatches_to 2.

### Blood — `extractors/blood_ts.py`, `tree-sitter-blood` 0.1.4 Graphify Labs fork
- `extract_blood` (552) calls `extract_blood_ast` (253). Python silently falls back to regex if the grammar is absent or AST extraction fails. graphify-rs should use only the AST path and report a missing grammar as an error.
- Python deliberately sends files containing a top-level `manifest_item` (`package.blood`, `workspace.blood`, migrations) to the regex extractor (332-340). This is distinct from fallback.
- First top-level `namespace` → `make_id(stem, "namespace", name)`, containing subsequent items (359-362).
- Impl/service functions → `.name()` with `method` (375-383); free functions → `name()` (386-388); types (407-409); enum variants → `case_of` (420-422); trait `implements` (442-453); named tests (487-489).
- Qualified calls: `blood_dispatch.py:34-130`. `Cart.new()` binds to the type's method; `std.num.by_key()` binds to a function in that namespace. Only a unique corpus-wide candidate, or failing that a unique same-file candidate, creates an edge.

## 6. Cross-file resolution

`extract()` starts at `extract.py:14394`. Each file produces nodes, local edges, and unresolved `raw_calls`. The corpus pass merges files, remaps IDs, and resolves imports starting at 14962. Unresolved sourceless stubs are rewired to a unique real definition with the same label (`extract.py:5485`). The shared call pass is at 15779-16490.

```text
index nodes by exact-case label, removing trailing "()" and a method's leading ".";
    exclude rationale nodes
for incremental builds, also index nodes of unchanged files

for each unresolved raw call:
    leave builtin calls, member calls, and ambiguous Python imports
        out of this shared pass
    candidates = nodes indexed under the callee name

    Rust scoped call module::function():
        filter by matching the qualifier right-to-left against candidate file paths
            (symbol_resolution.py:357-421)
        if exactly one survives -> EXTRACTED 1.0

    remove candidates from other language families

    if one candidate:       choose it
    else if several:        choose unique direct symbol import,
                       else choose unique imported module,
                       else choose disambiguate_ambiguous_candidates(),
                       else emit no edge

    if indirect callback:
        if target is callable: emit indirect_call INFERRED 0.85
    else if TypeScript/JavaScript caller and no import evidence:
        emit no edge                                  # extract.py:16436
    else if import evidence:
        emit calls EXTRACTED 1.0                      # extract.py:16461-16468
    else:
        emit calls INFERRED 0.85
    fold repeated sites into the existing edge
```

A Rust call to a type name is emitted as a reference/constructor rather than an ordinary function call. Import evidence is an import of the target symbol or of the file defining it (`extract.py:16272` onward). `Cargo.toml` package names and `tsconfig.json` aliases determine which imports point to local files.

`disambiguate_ambiguous_candidates` (`paths.py:483-540`):
1. Non-test caller: discard test candidates. Test caller: take a unique test candidate in the same file; else keep test candidates; if there are none, keep all candidates.
2. If one candidate remains, choose it.
3. Otherwise prefer the same file, then the same directory, then a unique longest common path prefix. If still ambiguous, emit nothing.

Language-specific resolvers run afterward in registration order (`extract.py:16528-16566`; `resolver_registry.py:59-88`) and handle mainly member calls skipped by the shared pass:

| Language | Resolver | Registered at |
|---|---|---|
| Swift | Receiver-typed member calls, `extract.py:6636-6859`; protocol dispatch, `swift_dispatch.py:40-46` | `extract.py:12296`, `12512` |
| Python | Qualified class-method calls, `extract.py:6908-7493` | `extract.py:12299` |
| TypeScript | Member calls through constructor-injected types, `extract.py:7501-7986` | `extract.py:12307` |
| Rust | `self.method()`, `extract.py:11135`; `Type::make()` and struct-literal receivers, `extract.py:11311` | `extract.py:12345`, `12348` |
| Blood | Qualified calls, `blood_dispatch.py:34-130` | `extract.py:12522` |

Python logs and skips a language resolver that raises an exception. Rust should report such errors.

## 7. Post-processing needed for explain and path

Required (`build.py:1816-2683`, `build_from_json`; `export.py:386-640`, `to_json`):

1. Normalize IDs and store paths relative to the scan root.
2. Merge duplicate nodes; disambiguate file labels with colliding basenames.
3. Sort edges by `(source, target, relation)`.
4. Remap or drop dangling endpoints. Missing import targets become external stub nodes.
5. Remove cross-language phantom edges and import self-loops.
6. **Keep one edge per unordered pair** (`build.py:2516-2600`):
   - `contains` and `method` win over a reverse usage edge such as `calls` or `indirect_call`.
   - Generic `references`, `uses`, and `mentions` never replace a specific relation.
   - `imports` does not replace `calls`.
   - Same relation: prefer EXTRACTED over INFERRED over AMBIGUOUS, then AST origin, then an edge with a source location, then the higher score.
   - Otherwise the incoming edge replaces the existing one.
   - Fold additional evidence into `also_seen` (`build.py:247-335`).
7. Fill missing confidence scores and write the top-level schema in section 2.

The CLI reads the assembled graph (`cli.py:3360` explain, `cli.py:3157` path). Skipping edge collapsing leaves 1,116 extra edges on full Shrike.

**Not required from Rust:** community detection, community labels, HTML visualization, reports, and LLM semantic extraction. Python `graphify cluster-only <dir>` can cluster the graph afterward. Gate 2 ignores the `Community:` line.

## 8. Acceptance checks

`parity/compare.py` implements Gates 1 and 1b; `parity/queries.py` implements Gate 2; `parity/bench.sh` implements Gate 3. See `README.md`. INFERRED recall is report-only.
