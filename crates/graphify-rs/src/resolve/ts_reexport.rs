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
        for (line, names) in file_sites {
            for name in names {
                if let Some(target) =
                    imported_module(&nodes, &file_nodes, &imports_by_file, path, name)
                {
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
    nodes: &std::collections::HashMap<&str, &crate::schema::Node>,
    file_nodes: &std::collections::HashMap<&str, &str>,
    imports_by_file: &std::collections::HashMap<&str, Vec<&crate::schema::Edge>>,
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
