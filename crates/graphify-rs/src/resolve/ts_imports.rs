// Ported from graphify/extractors/resolution.py:2000-2030, graphify/extractors/resolution.py:2368-2433
// and graphify/extractors/resolution.py:2896-2940 and graphify/extractors/resolution.py:3380-3463

use std::collections::HashMap;
use std::path::Path;

use rayon::prelude::*;

use crate::ids::{file_stem, make_id};
use crate::resolve::ts_parse::{
    default_export_name, default_local, file_name, module_of, named_pairs, parse,
};
use crate::schema::{Edge, FileExtraction};
use crate::typescript::is_js_ts;
use crate::typescript::paths::resolve_specifier;

pub fn bind(root: &Path, corpus: &mut FileExtraction) {
    crate::resolve::ts_resolve_index::clear();
    crate::resolve::ts_lookup::clear_lookup();
    remember_exports_clear();
    let files = js_files(corpus);
    let symbols = symbol_index(corpus);
    let exports = crate::resolve::ts_exports::export_index(root, corpus, &symbols);
    remember_exports(exports.clone());
    let defaults = default_exports(root, &files);
    crate::resolve::ts_ops::bump(files.len() as u64);
    let generation = crate::resolve::ts_parse::generation();
    let index = crate::resolve::ts_resolve_index::current(corpus);
    let lookup = crate::resolve::ts_lookup::snapshot(corpus, &exports);
    let chunks: Vec<Vec<Edge>> = files
        .par_iter()
        .map(|path| {
            crate::resolve::ts_parse::enter(generation);
            bind_file(root, path, &exports, &defaults, &index, &lookup)
        })
        .collect();
    for edges in chunks {
        corpus.edges.extend(edges);
    }
    crate::resolve::ts_lookup::clear_lookup();
    retarget_reexports(corpus, &exports);
    resolve_imported_refs(corpus);
    crate::resolve::ts_bind::retarget_named_imports(root, corpus, &exports);
    crate::resolve::ts_reexport::emit_local_reexports(root, corpus);
}

fn remember_exports_clear() {
    crate::resolve::ts_exports::clear_cached_exports();
}

fn remember_exports(exports: HashMap<(String, String), String>) {
    crate::resolve::ts_exports::remember_exports(exports);
}

pub(super) fn exports(root: &Path, corpus: &FileExtraction) -> HashMap<(String, String), String> {
    if let Some(exports) = crate::resolve::ts_exports::cached_exports() {
        return exports;
    }
    let symbols = symbol_index(corpus);
    crate::resolve::ts_exports::export_index(root, corpus, &symbols)
}

pub(super) fn js_files(corpus: &FileExtraction) -> Vec<String> {
    let mut files: Vec<String> = corpus
        .nodes
        .iter()
        .filter(|node| {
            is_js_ts(&node.source_file) && node.label == file_name(&node.source_file).into()
        })
        .map(|node| node.source_file.to_string())
        .collect();
    files.sort();
    files.dedup();
    files
}

fn symbol_index(corpus: &FileExtraction) -> HashMap<(String, String), String> {
    let mut index = HashMap::new();
    let index_cases: std::collections::HashSet<&str> = corpus
        .edges
        .iter()
        .filter(|edge| edge.relation == "case_of".into())
        .map(|edge| edge.target.as_ref())
        .collect();
    for node in &corpus.nodes {
        if !is_js_ts(&node.source_file) || node.label.starts_with('.') {
            continue;
        }
        let label = node.label.trim_end_matches("()");
        if label.is_empty() || label.contains('.') {
            continue;
        }
        let key = (node.source_file.to_string(), label.to_owned());
        let case_of = index_cases.contains(node.id.as_ref());
        let previous_case = index
            .get(&key)
            .is_some_and(|id: &String| index_cases.contains(id.as_str()));
        if case_of || !previous_case {
            let canonical = make_id(&[&file_stem(&node.source_file), label]);
            if case_of || node.id == canonical.into() || !index.contains_key(&key) {
                index.insert(key, node.id.to_string());
            }
        }
    }
    index
}

fn default_exports(root: &Path, files: &[String]) -> HashMap<String, String> {
    let generation = crate::resolve::ts_parse::generation();
    let found: Vec<(String, String)> = files
        .par_iter()
        .filter_map(|path| {
            crate::resolve::ts_parse::enter(generation);
            let source = crate::resolve::ts_parse::read_source(root, path)?;
            let name = default_export_name(path, &source)?;
            Some((path.clone(), name))
        })
        .collect();
    found.into_iter().collect()
}

fn bind_file(
    root: &Path,
    path: &str,
    symbols: &HashMap<(String, String), String>,
    defaults: &HashMap<String, String>,
    index: &crate::resolve::ts_resolve_index::TsResolveIndex,
    lookup: &crate::resolve::ts_lookup::Lookup,
) -> Vec<Edge> {
    let Some(source) = crate::resolve::ts_parse::read_source(root, path) else {
        return Vec::new();
    };
    let Some(tree) = parse(path, &source) else {
        return Vec::new();
    };
    let file_id = make_id(&[&file_stem(path)]);
    let mut extra = Vec::new();
    let ctx = FactCtx {
        source: &source,
        path,
        root,
        file_id: &file_id,
        symbols,
        defaults,
        index,
        lookup,
    };
    walk_facts(tree.root_node(), &ctx, &mut extra);
    extra
}

fn retarget_reexports(corpus: &mut FileExtraction, symbols: &HashMap<(String, String), String>) {
    let nodes: HashMap<&str, &crate::schema::Node> = corpus
        .nodes
        .iter()
        .map(|node| (node.id.as_ref(), node))
        .collect();
    let shared = crate::resolve::ts_resolve_index::current(corpus);
    let lookup = crate::resolve::ts_lookup::snapshot(corpus, symbols);
    let mut reexports_by_file: HashMap<&str, Vec<&str>> = HashMap::new();
    for (file, targets) in &shared.reexports {
        crate::resolve::ts_ops::bump(targets.len() as u64);
        reexports_by_file.insert(file.as_ref(), targets.iter().map(AsRef::as_ref).collect());
    }
    let pending: Vec<(usize, String, String)> = corpus
        .edges
        .iter()
        .enumerate()
        .filter(|(_, edge)| edge.relation == "re_exports".into())
        .filter(|(_, edge)| {
            edge.context.as_deref() != Some("export")
                && !nodes.get(edge.target.as_ref()).is_some_and(|node| {
                    node.label.trim_end_matches("()")
                        == edge
                            .target
                            .rsplit('_')
                            .next()
                            .unwrap_or(edge.target.as_ref())
                })
        })
        .map(|(index, edge)| {
            let name = edge
                .target
                .rsplit('_')
                .next()
                .unwrap_or(edge.target.as_ref())
                .to_owned();
            (index, edge.source_file.to_string(), name)
        })
        .collect();
    let mut updates = Vec::new();
    for (index, source_file, name) in pending {
        let files: Vec<String> = reexports_by_file
            .get(source_file.as_str())
            .into_iter()
            .flatten()
            .filter_map(|target| {
                nodes.get(target).and_then(|node| {
                    (node.label == file_name(&node.source_file).into())
                        .then(|| node.source_file.to_string())
                })
            })
            .collect();
        for file in files {
            crate::resolve::ts_ops::bump(1);
            if let Some(id) =
                lookup_export_ci(symbols, lookup.as_ref(), shared.as_ref(), &file, &name)
            {
                updates.push((index, id));
                break;
            }
        }
    }
    for (index, id) in updates {
        if let Some(edge) = corpus.edges.get_mut(index) {
            edge.target = id.into();
        }
    }
    crate::resolve::ts_resolve_index::invalidate_edges();
}

fn resolve_imported_refs(corpus: &mut FileExtraction) {
    let index = crate::resolve::ts_index::GraphIndex::new(corpus);
    let mut imports: HashMap<String, Vec<(String, String)>> = HashMap::new();
    let mut import_order: Vec<(String, String, String)> = Vec::new();
    for edge in &corpus.edges {
        if edge.relation != "imports".into() {
            continue;
        }
        let Some(label) = index
            .node(corpus, &edge.target)
            .map(|node| node.label.trim_end_matches("()").to_owned())
        else {
            continue;
        };
        import_order.push((
            edge.source_file.to_string(),
            label.clone(),
            edge.target.to_string(),
        ));
        imports
            .entry(edge.source_file.to_string())
            .or_default()
            .push((label, edge.target.to_string()));
    }
    let mut updates = Vec::new();
    for (slot, edge) in corpus.edges.iter().enumerate() {
        crate::resolve::ts_ops::bump(1);
        if edge.relation != "references".into() {
            continue;
        }
        let target_node = index.node(corpus, &edge.target);
        let file_target =
            target_node.is_some_and(|node| node.label == file_name(&node.source_file).into());
        if !file_target && target_node.is_some_and(|node| !node.source_file.is_empty()) {
            continue;
        }
        if file_target {
            let stem = target_node
                .map(|node| {
                    node.label
                        .rsplit_once('.')
                        .map(|(stem, _)| stem)
                        .unwrap_or(node.label.as_ref())
                        .to_owned()
                })
                .unwrap_or_default();
            let owner_file = target_node
                .map(|node| node.source_file.to_string())
                .unwrap_or_default();
            let hits: Vec<String> = imports
                .get(edge.source_file.as_ref())
                .into_iter()
                .flatten()
                .filter(|(label, target)| {
                    crate::resolve::ts_ops::bump(1);
                    label == &stem
                        || index
                            .node(corpus, target)
                            .is_some_and(|node| node.source_file.as_ref() == owner_file)
                })
                .map(|(_, target)| target.clone())
                .collect();
            let mut unique = hits;
            unique.sort_unstable();
            unique.dedup();
            if let [target] = unique.as_slice() {
                updates.push((slot, target.clone()));
            }
            continue;
        }
        if let Some((_, _, target)) = import_order.iter().find(|(file, label, target)| {
            file.as_str() == edge.source_file.as_ref()
                && crate::ids::make_id(&[label]).as_str() == edge.target.as_ref()
                || target.as_str() == edge.target.as_ref()
        }) {
            updates.push((slot, target.clone()));
        }
    }
    for (slot, target) in updates {
        if let Some(edge) = corpus.edges.get_mut(slot) {
            edge.target = target.into();
        }
    }
    crate::resolve::ts_resolve_index::invalidate_edges();
}

struct FactCtx<'a> {
    source: &'a str,
    path: &'a str,
    root: &'a Path,
    file_id: &'a str,
    symbols: &'a HashMap<(String, String), String>,
    defaults: &'a HashMap<String, String>,
    index: &'a crate::resolve::ts_resolve_index::TsResolveIndex,
    lookup: &'a crate::resolve::ts_lookup::Lookup,
}

fn walk_facts(node: tree_sitter::Node, ctx: &FactCtx, extra: &mut Vec<Edge>) {
    match node.kind() {
        "import_statement" => bind_import(node, ctx, extra),
        "class_declaration" | "abstract_class_declaration" | "interface_declaration" => {
            heritage(node, ctx, extra);
        }
        _ => {}
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        crate::resolve::ts_ops::bump(1);
        walk_facts(child, ctx, extra);
    }
}

fn bind_import(node: tree_sitter::Node, ctx: &FactCtx, extra: &mut Vec<Edge>) {
    let Some(raw) = module_of(node, ctx.source) else {
        return;
    };
    let Some(target) = resolve_specifier(ctx.root, ctx.path, &raw) else {
        return;
    };
    let line = node.start_position().row + 1;
    if let Some(local) = default_local(node, ctx.source) {
        let imported = ctx.defaults.get(&target).cloned().unwrap_or(local);
        if let Some(id) = lookup_export(ctx, &target, &imported) {
            extra.push(symbol_import(ctx.file_id, &id, ctx.path, line));
        }
    }
    for (imported, _) in named_pairs(node, ctx.source, "import_specifier") {
        crate::resolve::ts_ops::bump(1);
        if let Some(id) = lookup_export(ctx, &target, &imported) {
            extra.push(symbol_import(ctx.file_id, &id, ctx.path, line));
        }
    }
}

fn heritage(node: tree_sitter::Node, ctx: &FactCtx, extra: &mut Vec<Edge>) {
    let Some(name_node) = node.child_by_field_name("name") else {
        return;
    };
    let name = crate::syntax::text(name_node, ctx.source);
    let Some(class_id) = ctx.index.exact_in_file(ctx.path, name).map(str::to_owned) else {
        return;
    };
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "class_heritage" {
            let mut saw = false;
            let mut inner = child.walk();
            for clause in child.children(&mut inner) {
                crate::resolve::ts_ops::bump(1);
                if clause.kind() == "extends_clause" {
                    saw = true;
                    emit_heritage(&class_id, clause, ctx, extra, "inherits");
                } else if clause.kind() == "implements_clause" {
                    saw = true;
                    emit_heritage(&class_id, clause, ctx, extra, "implements");
                }
            }
            if !saw {
                emit_heritage(&class_id, child, ctx, extra, "inherits");
            }
        } else if child.kind() == "extends_type_clause" {
            emit_heritage(&class_id, child, ctx, extra, "inherits");
        }
    }
}

fn emit_heritage(
    class_id: &str,
    clause: tree_sitter::Node,
    ctx: &FactCtx,
    extra: &mut Vec<Edge>,
    relation: &str,
) {
    let line = clause.start_position().row + 1;
    let mut cursor = clause.walk();
    for child in clause.named_children(&mut cursor) {
        crate::resolve::ts_ops::bump(1);
        let raw = crate::syntax::text(child, ctx.source);
        let name = raw
            .split('<')
            .next()
            .unwrap_or(raw)
            .rsplit('.')
            .next()
            .unwrap_or(raw);
        if name.is_empty() {
            continue;
        }
        if let Some(target) = resolve_type(ctx, name) {
            extra.push(Edge {
                source: class_id.to_owned().into(),
                target: target.into(),
                relation: relation.to_owned().into(),
                context: Some("type".to_owned()),
                source_file: ctx.path.to_owned().into(),
                source_location: Some(format!("L{line}")),
                weight: Some(1.0),
                ..Edge::default()
            });
        }
    }
}

fn resolve_type(ctx: &FactCtx, name: &str) -> Option<String> {
    if let Some(id) = ctx.index.exact_in_file(ctx.path, name) {
        return Some(id.to_owned());
    }
    ctx.index.import_targets.get(ctx.path).and_then(|targets| {
        targets.iter().find_map(|target| {
            ctx.index.node(target).and_then(|node| {
                (node.label.trim_end_matches("()") == name).then(|| target.to_string())
            })
        })
    })
}

pub(super) fn lookup_export_ci(
    symbols: &HashMap<(String, String), String>,
    lookup: &crate::resolve::ts_lookup::Lookup,
    index: &crate::resolve::ts_resolve_index::TsResolveIndex,
    target: &str,
    name: &str,
) -> Option<String> {
    if let Some(id) = crate::resolve::ts_lookup::lookup_export_seen(
        lookup,
        symbols,
        target,
        name,
        &mut Vec::new(),
    ) {
        return Some(id);
    }
    let folded = crate::resolve::ts_lookup::folded_ids(lookup, target, name);
    if let [id] = folded.as_slice() {
        return Some(id.clone());
    }
    let functions: Vec<String> = folded
        .iter()
        .filter(|id| {
            index
                .node(id)
                .is_some_and(|node| node.callable && !node.callable_class)
        })
        .cloned()
        .collect();
    match functions.as_slice() {
        [id] => Some(id.clone()),
        _ => None,
    }
}

fn lookup_export(ctx: &FactCtx, target: &str, name: &str) -> Option<String> {
    crate::resolve::ts_lookup::lookup_export_seen(
        ctx.lookup,
        ctx.symbols,
        target,
        name,
        &mut Vec::new(),
    )
}

fn symbol_import(file_id: &str, target: &str, path: &str, line: usize) -> Edge {
    Edge {
        source: file_id.to_owned().into(),
        target: target.to_owned().into(),
        relation: "imports".to_owned().into(),
        context: Some("import".to_owned()),
        source_file: path.to_owned().into(),
        source_location: Some(format!("L{line}")),
        weight: Some(1.0),
        ..Edge::default()
    }
}
