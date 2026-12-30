// Ported from graphify/extractors/resolution.py:2000-2030, graphify/extractors/resolution.py:2368-2433
// and graphify/extractors/resolution.py:2896-2940 and graphify/extractors/resolution.py:3380-3463

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use crate::ids::{file_stem, make_id};
use crate::resolve::ts_parse::{
    default_export_name, default_local, file_name, module_of, named_pairs, parse,
};
use crate::schema::{Edge, FileExtraction};
use crate::typescript::is_js_ts;
use crate::typescript::paths::resolve_specifier;

pub fn bind(root: &Path, corpus: &mut FileExtraction) {
    let files = js_files(corpus);
    let symbols = symbol_index(corpus);
    let exports = crate::resolve::ts_exports::export_index(root, corpus, &symbols);
    let defaults = default_exports(root, &files);
    for path in &files {
        bind_file(root, path, corpus, &exports, &defaults);
    }
    retarget_reexports(corpus, &exports);
    resolve_imported_refs(corpus);
    crate::resolve::ts_bind::retarget_named_imports(root, corpus, &exports);
    crate::resolve::ts_reexport::emit_local_reexports(root, corpus);
}

pub(super) fn exports(root: &Path, corpus: &FileExtraction) -> HashMap<(String, String), String> {
    let symbols = symbol_index(corpus);
    crate::resolve::ts_exports::export_index(root, corpus, &symbols)
}

pub(super) fn js_files(corpus: &FileExtraction) -> Vec<String> {
    let mut files: Vec<String> = corpus
        .nodes
        .iter()
        .filter(|node| is_js_ts(&node.source_file) && node.label == file_name(&node.source_file))
        .map(|node| node.source_file.clone())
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
        .filter(|edge| edge.relation == "case_of")
        .map(|edge| edge.target.as_str())
        .collect();
    for node in &corpus.nodes {
        if !is_js_ts(&node.source_file) || node.label.starts_with('.') {
            continue;
        }
        let label = node.label.trim_end_matches("()");
        if label.is_empty() || label.contains('.') {
            continue;
        }
        let key = (node.source_file.clone(), label.to_owned());
        let case_of = index_cases.contains(node.id.as_str());
        let previous_case = index
            .get(&key)
            .is_some_and(|id: &String| index_cases.contains(id.as_str()));
        if case_of || !previous_case {
            let canonical = make_id(&[&file_stem(&node.source_file), label]);
            if case_of || node.id == canonical || !index.contains_key(&key) {
                index.insert(key, node.id.clone());
            }
        }
    }
    index
}

fn default_exports(root: &Path, files: &[String]) -> HashMap<String, String> {
    let mut defaults = HashMap::new();
    for path in files {
        let Ok(source) = fs::read_to_string(root.join(path)) else {
            continue;
        };
        if let Some(name) = default_export_name(path, &source) {
            defaults.insert(path.clone(), name);
        }
    }
    defaults
}

fn bind_file(
    root: &Path,
    path: &str,
    corpus: &mut FileExtraction,
    symbols: &HashMap<(String, String), String>,
    defaults: &HashMap<String, String>,
) {
    let Ok(source) = fs::read_to_string(root.join(path)) else {
        return;
    };
    let Some(tree) = parse(path, &source) else {
        return;
    };
    let file_id = make_id(&[&file_stem(path)]);
    let mut extra = Vec::new();
    let ctx = FactCtx {
        source: &source,
        path,
        root,
        file_id: &file_id,
        corpus,
        symbols,
        defaults,
    };
    walk_facts(tree.root_node(), &ctx, &mut extra);
    corpus.edges.extend(extra);
}

fn retarget_reexports(corpus: &mut FileExtraction, symbols: &HashMap<(String, String), String>) {
    let pending: Vec<(usize, String, String)> = corpus
        .edges
        .iter()
        .enumerate()
        .filter(|(_, edge)| edge.relation == "re_exports")
        .filter(|(_, edge)| {
            edge.context.as_deref() != Some("export")
                && !corpus.nodes.iter().any(|node| {
                    node.id == edge.target
                        && node.label.trim_end_matches("()")
                            == edge
                                .target
                                .rsplit('_')
                                .next()
                                .unwrap_or(edge.target.as_str())
                })
        })
        .map(|(index, edge)| {
            let name = edge
                .target
                .rsplit('_')
                .next()
                .unwrap_or(edge.target.as_str())
                .to_owned();
            (index, edge.source_file.clone(), name)
        })
        .collect();
    let mut updates = Vec::new();
    for (index, source_file, name) in pending {
        let files: Vec<String> = corpus
            .edges
            .iter()
            .filter(|other| other.source_file == source_file && other.relation == "re_exports")
            .filter_map(|other| {
                corpus.nodes.iter().find_map(|node| {
                    (node.id == other.target && node.label == file_name(&node.source_file))
                        .then(|| node.source_file.clone())
                })
            })
            .collect();
        for file in files {
            if let Some(id) = lookup_export_ci(symbols, corpus, &file, &name) {
                updates.push((index, id));
                break;
            }
        }
    }
    for (index, id) in updates {
        if let Some(edge) = corpus.edges.get_mut(index) {
            edge.target = id;
        }
    }
}

fn resolve_imported_refs(corpus: &mut FileExtraction) {
    let index = crate::resolve::ts_index::GraphIndex::new(corpus);
    let imports: Vec<(String, String, String)> = corpus
        .edges
        .iter()
        .filter(|edge| edge.relation == "imports")
        .filter_map(|edge| {
            let label = index
                .node(corpus, &edge.target)
                .map(|node| node.label.trim_end_matches("()").to_owned())?;
            Some((edge.source_file.clone(), label, edge.target.clone()))
        })
        .collect();
    let mut updates = Vec::new();
    for (slot, edge) in corpus.edges.iter().enumerate() {
        if edge.relation != "references" {
            continue;
        }
        let target_node = index.node(corpus, &edge.target);
        let file_target =
            target_node.is_some_and(|node| node.label == file_name(&node.source_file));
        if !file_target && target_node.is_some_and(|node| !node.source_file.is_empty()) {
            continue;
        }
        if file_target {
            let stem = target_node
                .map(|node| {
                    node.label
                        .rsplit_once('.')
                        .map(|(stem, _)| stem)
                        .unwrap_or(node.label.as_str())
                        .to_owned()
                })
                .unwrap_or_default();
            let owner_file = target_node
                .map(|node| node.source_file.clone())
                .unwrap_or_default();
            let hits: Vec<String> = imports
                .iter()
                .filter(|(file, label, target)| {
                    file == &edge.source_file
                        && (label == &stem
                            || index
                                .node(corpus, target)
                                .is_some_and(|node| node.source_file == owner_file))
                })
                .map(|(_, _, target)| target.clone())
                .collect();
            let mut unique = hits;
            unique.sort_unstable();
            unique.dedup();
            if let [target] = unique.as_slice() {
                updates.push((slot, target.clone()));
            }
            continue;
        }
        if let Some((_, _, target)) = imports.iter().find(|(file, label, target)| {
            file == &edge.source_file && crate::ids::make_id(&[label]) == edge.target
                || target == &edge.target
        }) {
            updates.push((slot, target.clone()));
        }
    }
    for (slot, target) in updates {
        if let Some(edge) = corpus.edges.get_mut(slot) {
            edge.target = target;
        }
    }
}

struct FactCtx<'a> {
    source: &'a str,
    path: &'a str,
    root: &'a Path,
    file_id: &'a str,
    corpus: &'a FileExtraction,
    symbols: &'a HashMap<(String, String), String>,
    defaults: &'a HashMap<String, String>,
}

fn walk_facts(node: tree_sitter::Node, ctx: &FactCtx, extra: &mut Vec<Edge>) {
    match node.kind() {
        "import_statement" => bind_import(node, ctx, extra),
        "class_declaration" | "abstract_class_declaration" | "interface_declaration" => {
            heritage(node, ctx.source, ctx.path, ctx.corpus, extra);
        }
        _ => {}
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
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
        if let Some(id) = lookup_export(ctx.symbols, ctx.corpus, &target, &imported) {
            extra.push(symbol_import(ctx.file_id, &id, ctx.path, line));
        }
    }
    for (imported, _) in named_pairs(node, ctx.source, "import_specifier") {
        if let Some(id) = lookup_export(ctx.symbols, ctx.corpus, &target, &imported) {
            extra.push(symbol_import(ctx.file_id, &id, ctx.path, line));
        }
    }
}

fn heritage(
    node: tree_sitter::Node,
    source: &str,
    path: &str,
    corpus: &FileExtraction,
    extra: &mut Vec<Edge>,
) {
    let Some(name_node) = node.child_by_field_name("name") else {
        return;
    };
    let name = crate::syntax::text(name_node, source);
    let Some(class_id) = corpus
        .nodes
        .iter()
        .find(|item| item.source_file == path && item.label == name)
    else {
        return;
    };
    let class_id = class_id.id.clone();
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "class_heritage" {
            let mut saw = false;
            let mut inner = child.walk();
            for clause in child.children(&mut inner) {
                if clause.kind() == "extends_clause" {
                    saw = true;
                    emit_heritage(&class_id, clause, source, path, corpus, extra, "inherits");
                } else if clause.kind() == "implements_clause" {
                    saw = true;
                    emit_heritage(&class_id, clause, source, path, corpus, extra, "implements");
                }
            }
            if !saw {
                emit_heritage(&class_id, child, source, path, corpus, extra, "inherits");
            }
        } else if child.kind() == "extends_type_clause" {
            emit_heritage(&class_id, child, source, path, corpus, extra, "inherits");
        }
    }
}

fn emit_heritage(
    class_id: &str,
    clause: tree_sitter::Node,
    source: &str,
    path: &str,
    corpus: &FileExtraction,
    extra: &mut Vec<Edge>,
    relation: &str,
) {
    let line = clause.start_position().row + 1;
    let mut cursor = clause.walk();
    for child in clause.named_children(&mut cursor) {
        let raw = crate::syntax::text(child, source);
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
        if let Some(target) = resolve_type(corpus, path, name) {
            extra.push(Edge {
                source: class_id.to_owned(),
                target,
                relation: relation.to_owned(),
                context: Some("type".to_owned()),
                source_file: path.to_owned(),
                source_location: Some(format!("L{line}")),
                weight: Some(1.0),
                ..Edge::default()
            });
        }
    }
}

fn resolve_type(corpus: &FileExtraction, path: &str, name: &str) -> Option<String> {
    if let Some(node) = corpus
        .nodes
        .iter()
        .find(|node| node.source_file == path && node.label == name)
    {
        return Some(node.id.clone());
    }
    let imported = corpus.edges.iter().find(|edge| {
        edge.source_file == path
            && edge.relation == "imports"
            && corpus
                .nodes
                .iter()
                .any(|node| node.id == edge.target && node.label.trim_end_matches("()") == name)
    });
    imported.map(|edge| edge.target.clone())
}

fn star_reexport(corpus: &FileExtraction, from: &str, to: &str) -> bool {
    !corpus.edges.iter().any(|edge| {
        edge.source_file == from
            && edge.relation == "re_exports"
            && corpus.nodes.iter().any(|node| {
                node.id == edge.target
                    && node.source_file == to
                    && node.label != file_name(&node.source_file)
            })
    })
}

pub(super) fn lookup_export_ci(
    symbols: &HashMap<(String, String), String>,
    corpus: &FileExtraction,
    target: &str,
    name: &str,
) -> Option<String> {
    if let Some(id) = lookup_export(symbols, corpus, target, name) {
        return Some(id);
    }
    let want = crate::ids::normalize_id(name);
    let folded: Vec<String> = symbols
        .iter()
        .filter(|((file, label), _)| file == target && crate::ids::normalize_id(label) == want)
        .map(|(_, id)| id.clone())
        .collect();
    if let [id] = folded.as_slice() {
        return Some(id.clone());
    }
    let functions: Vec<String> = folded
        .iter()
        .filter(|id| {
            corpus
                .nodes
                .iter()
                .any(|node| node.id == **id && node.callable && !node.callable_class)
        })
        .cloned()
        .collect();
    match functions.as_slice() {
        [id] => Some(id.clone()),
        _ => None,
    }
}

fn lookup_export(
    symbols: &HashMap<(String, String), String>,
    corpus: &FileExtraction,
    target: &str,
    name: &str,
) -> Option<String> {
    lookup_export_seen(symbols, corpus, target, name, &mut Vec::new())
}

fn lookup_export_seen(
    symbols: &HashMap<(String, String), String>,
    corpus: &FileExtraction,
    target: &str,
    name: &str,
    seen: &mut Vec<String>,
) -> Option<String> {
    if seen.iter().any(|item| item == target) || seen.len() > 12 {
        return None;
    }
    seen.push(target.to_owned());
    if let Some(id) = symbols.get(&(target.to_owned(), name.to_owned())) {
        return Some(id.clone());
    }
    let want = crate::ids::normalize_id(name);
    let folded: Vec<String> = symbols
        .iter()
        .filter(|((file, label), _)| file == target && crate::ids::normalize_id(label) == want)
        .map(|(_, id)| id.clone())
        .collect();
    if let [id] = folded.as_slice() {
        return Some(id.clone());
    }
    let file_id = make_id(&[&file_stem(target)]);
    for edge in &corpus.edges {
        if edge.source != file_id || edge.relation != "re_exports" {
            continue;
        }
        if let Some(node) = corpus.nodes.iter().find(|node| node.id == edge.target) {
            let label = node.label.trim_end_matches("()");
            if label == name {
                return Some(node.id.clone());
            }
            if node.label == file_name(&node.source_file)
                && star_reexport(corpus, target, &node.source_file)
                && let Some(id) = lookup_export_seen(symbols, corpus, &node.source_file, name, seen)
            {
                return Some(id);
            }
        }
    }
    None
}

fn symbol_import(file_id: &str, target: &str, path: &str, line: usize) -> Edge {
    Edge {
        source: file_id.to_owned(),
        target: target.to_owned(),
        relation: "imports".to_owned(),
        context: Some("import".to_owned()),
        source_file: path.to_owned(),
        source_location: Some(format!("L{line}")),
        weight: Some(1.0),
        ..Edge::default()
    }
}
