// Ported from graphify/extractors/resolution.py:1851-1892

use std::path::Path;

use rayon::prelude::*;

use crate::ids::{file_stem, make_id};
use crate::resolve::ts_imports::js_files;
use crate::resolve::ts_parse::{file_name, module_of, parse};
use crate::schema::{Edge, FileExtraction};

pub(super) fn emit_local_reexports(root: &Path, corpus: &mut FileExtraction) {
    let files = js_files(corpus);
    let nodes: std::collections::HashMap<&str, &crate::schema::Node> = corpus
        .nodes
        .iter()
        .map(|node| (node.id.as_ref(), node))
        .collect();
    let file_nodes: std::collections::HashMap<&str, &str> = corpus
        .nodes
        .iter()
        .filter(|node| node.label == file_name(&node.source_file).into())
        .map(|node| (node.source_file.as_ref(), node.id.as_ref()))
        .collect();
    let mut imports_by_file: std::collections::HashMap<&str, Vec<&crate::schema::Edge>> =
        std::collections::HashMap::new();
    for edge in &corpus.edges {
        if edge.relation == "imports".into() {
            imports_by_file
                .entry(edge.source_file.as_ref())
                .or_default()
                .push(edge);
        }
    }
    let generation = crate::resolve::ts_parse::generation();
    let sites: Vec<Vec<(String, Vec<String>)>> = files
        .par_iter()
        .map(|path| {
            crate::resolve::ts_parse::enter(generation);
            reexport_sites(root, path)
        })
        .collect();
    let mut extra = Vec::new();
    for (path, file_sites) in files.iter().zip(sites.iter()) {
        let file_id = make_id(&[&file_stem(path)]);
        let mut defaults = None;
        for (line, names) in file_sites {
            for name in names {
                let target = imported_module(&imports_by_file, &nodes, &file_nodes, path, name)
                    .or_else(|| {
                        defaults
                            .get_or_insert_with(|| default_imports(root, path, &nodes, &file_nodes))
                            .get(name)
                            .cloned()
                    });
                if let Some(target) = target {
                    extra.push(Edge {
                        source: file_id.clone().into(),
                        target: target.into(),
                        relation: "re_exports".to_owned().into(),
                        context: Some("export".to_owned()),
                        source_file: path.clone().into(),
                        source_location: Some(line.clone()),
                        weight: Some(1.0),
                        ..Edge::default()
                    });
                }
            }
        }
    }
    corpus.edges.extend(extra);
}

fn reexport_sites(root: &Path, path: &str) -> Vec<(String, Vec<String>)> {
    let mut sites = Vec::new();
    let Some(source) = crate::resolve::ts_parse::read_source(root, path) else {
        return sites;
    };
    let Some(tree) = parse(path, &source) else {
        return sites;
    };
    let mut stack = vec![tree.root_node()];
    while let Some(node) = stack.pop() {
        if node.kind() == "export_statement" && module_of(node, &source).is_none() {
            let mut names = exported_locals(node, &source);
            names.extend(exported_aliases(node, &source));
            sites.push((format!("L{}", crate::syntax::line(node)), names));
        }
        for child in crate::syntax::children(node) {
            stack.push(child);
        }
    }
    sites
}

fn exported_aliases(node: tree_sitter::Node, source: &str) -> Vec<String> {
    let mut names = Vec::new();
    let Some(declaration) = node.child_by_field_name("declaration") else {
        return names;
    };
    if declaration.kind() != "lexical_declaration" {
        return names;
    }
    for child in crate::syntax::children(declaration) {
        if child.kind() != "variable_declarator" {
            continue;
        }
        let Some(value) = child.child_by_field_name("value") else {
            continue;
        };
        if value.kind() == "identifier" {
            names.push(crate::syntax::text(value, source).to_owned());
        }
    }
    names
}

fn exported_locals(node: tree_sitter::Node, source: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut stack = vec![node];
    while let Some(current) = stack.pop() {
        for child in crate::syntax::children(current) {
            if child.kind() == "export_specifier"
                && let Some(name) = child.child_by_field_name("name")
            {
                names.push(crate::syntax::text(name, source).to_owned());
            } else {
                stack.push(child);
            }
        }
    }
    names
}

fn imported_module(
    imports_by_file: &std::collections::HashMap<&str, Vec<&crate::schema::Edge>>,
    nodes: &std::collections::HashMap<&str, &crate::schema::Node>,
    file_nodes: &std::collections::HashMap<&str, &str>,
    path: &str,
    name: &str,
) -> Option<String> {
    let symbol = imports_by_file.get(path)?.iter().find(|edge| {
        nodes
            .get(edge.target.as_ref())
            .is_some_and(|node| node.label.trim_end_matches("()") == name)
    })?;
    let source_file = &nodes.get(symbol.target.as_ref())?.source_file;
    file_nodes
        .get(source_file.as_ref())
        .map(|id| (*id).to_owned())
}

fn default_imports(
    root: &Path,
    path: &str,
    nodes: &std::collections::HashMap<&str, &crate::schema::Node>,
    file_nodes: &std::collections::HashMap<&str, &str>,
) -> std::collections::HashMap<String, String> {
    let mut found = std::collections::HashMap::new();
    let Some(source) = crate::resolve::ts_parse::read_source(root, path) else {
        return found;
    };
    let Some(tree) = parse(path, &source) else {
        return found;
    };
    let mut stack = vec![tree.root_node()];
    while let Some(node) = stack.pop() {
        if node.kind() == "import_statement"
            && let Some(name) = default_local(node, &source)
            && let Some(raw) = module_of(node, &source)
            && let Some(module) = crate::typescript::paths::resolve_specifier(root, path, &raw)
            && let Some(id) = module_node(&module, nodes, file_nodes)
        {
            found.insert(name, id);
        }
        for child in crate::syntax::children(node) {
            stack.push(child);
        }
    }
    found
}

fn module_node(
    module: &str,
    nodes: &std::collections::HashMap<&str, &crate::schema::Node>,
    file_nodes: &std::collections::HashMap<&str, &str>,
) -> Option<String> {
    if let Some(id) = file_nodes.get(module) {
        return Some((*id).to_owned());
    }
    let stem = file_stem(module);
    if nodes.contains_key(stem.as_str()) {
        return Some(stem);
    }
    if module.ends_with(".json") {
        return Some(make_id(&[&stem]));
    }
    None
}

fn default_local(node: tree_sitter::Node, source: &str) -> Option<String> {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() != "import_clause" {
            continue;
        }
        let mut inner = child.walk();
        for item in child.named_children(&mut inner) {
            if item.kind() == "identifier" {
                return Some(crate::syntax::text(item, source).to_owned());
            }
        }
    }
    None
}
