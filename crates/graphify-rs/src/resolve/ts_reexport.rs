// Ported from graphify/extractors/resolution.py:1851-1892

use std::fs;
use std::path::Path;

use crate::ids::{file_stem, make_id};
use crate::resolve::ts_imports::js_files;
use crate::resolve::ts_parse::{file_name, module_of, parse};
use crate::schema::{Edge, FileExtraction};

pub(super) fn emit_local_reexports(root: &Path, corpus: &mut FileExtraction) {
    let files = js_files(corpus);
    let mut extra = Vec::new();
    for path in &files {
        let Ok(source) = fs::read_to_string(root.join(path)) else {
            continue;
        };
        let Some(tree) = parse(path, &source) else {
            continue;
        };
        let file_id = make_id(&[&file_stem(path)]);
        let mut stack = vec![tree.root_node()];
        while let Some(node) = stack.pop() {
            if node.kind() == "export_statement" && module_of(node, &source).is_none() {
                for name in exported_locals(node, &source) {
                    if let Some(target) = imported_module(corpus, path, &name) {
                        extra.push(Edge {
                            source: file_id.clone(),
                            target,
                            relation: "re_exports".to_owned(),
                            context: Some("export".to_owned()),
                            source_file: path.clone(),
                            source_location: Some(format!("L{}", crate::syntax::line(node))),
                            weight: Some(1.0),
                            ..Edge::default()
                        });
                    }
                }
            }
            for child in crate::syntax::children(node) {
                stack.push(child);
            }
        }
    }
    corpus.edges.extend(extra);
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

fn imported_module(corpus: &FileExtraction, path: &str, name: &str) -> Option<String> {
    let symbol = corpus.edges.iter().find(|edge| {
        edge.source_file == path
            && edge.relation == "imports"
            && corpus
                .nodes
                .iter()
                .any(|node| node.id == edge.target && node.label.trim_end_matches("()") == name)
    })?;
    let source_file = corpus
        .nodes
        .iter()
        .find(|node| node.id == symbol.target)?
        .source_file
        .clone();
    corpus.nodes.iter().find_map(|node| {
        (node.source_file == source_file && node.label == file_name(&node.source_file))
            .then(|| node.id.clone())
    })
}
