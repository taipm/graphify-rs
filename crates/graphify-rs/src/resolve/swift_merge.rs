// Ported from graphify/extract.py:6151-6249

use std::collections::{HashMap, HashSet};

use crate::schema::FileExtraction;

pub fn merge(corpus: &mut FileExtraction) {
    let extensions: HashSet<String> = corpus
        .nodes
        .iter()
        .filter(|node| marked(node, "swift_extension"))
        .map(|node| node.id.clone())
        .collect();
    if extensions.is_empty() {
        collapse_shadowed_contains(corpus);
        strip_marks(corpus);
        return;
    }
    let contained: HashSet<&str> = corpus
        .edges
        .iter()
        .filter(|edge| edge.relation == "contains")
        .map(|edge| edge.target.as_str())
        .collect();
    let mut canonical: HashMap<String, Vec<String>> = HashMap::new();
    for node in &corpus.nodes {
        if extensions.contains(&node.id) || node.source_file.is_empty() {
            continue;
        }
        if !node.source_file.ends_with(".swift") || !contained.contains(node.id.as_str()) {
            continue;
        }
        if node.label.contains('.')
            || crate::builtins::LANGUAGE_GLOBALS.contains(&node.label.as_str())
        {
            continue;
        }
        canonical
            .entry(node.label.clone())
            .or_default()
            .push(node.id.clone());
    }
    let mut rewrite = HashMap::new();
    for node in &corpus.nodes {
        if !extensions.contains(&node.id) {
            continue;
        }
        let label = extension_label(node);
        if let Some(ids) = canonical.get(&label)
            && let [target] = ids.as_slice()
        {
            rewrite.insert(node.id.clone(), target.clone());
        }
    }
    if rewrite.is_empty() {
        collapse_shadowed_contains(corpus);
        strip_marks(corpus);
        return;
    }
    let mut edges = Vec::with_capacity(corpus.edges.len());
    for mut edge in corpus.edges.drain(..) {
        let rewritten = rewrite.contains_key(&edge.source) || rewrite.contains_key(&edge.target);
        if let Some(target) = rewrite.get(&edge.source) {
            edge.source.clone_from(target);
        }
        if let Some(target) = rewrite.get(&edge.target) {
            edge.target.clone_from(target);
        }
        if rewritten && edge.source == edge.target {
            continue;
        }
        edges.push(edge);
    }
    corpus.edges = edges;
    corpus.nodes.retain(|node| !rewrite.contains_key(&node.id));
    collapse_shadowed_contains(corpus);
    strip_marks(corpus);
}

fn collapse_shadowed_contains(corpus: &mut FileExtraction) {
    let methods: HashSet<(String, String)> = corpus
        .edges
        .iter()
        .filter(|edge| edge.relation == "method")
        .map(|edge| (edge.source.clone(), edge.target.clone()))
        .collect();
    corpus.edges.retain(|edge| {
        edge.relation != "contains"
            || !methods.contains(&(edge.source.clone(), edge.target.clone()))
    });
}

fn extension_label(node: &crate::schema::Node) -> String {
    node.metadata
        .as_ref()
        .and_then(|metadata| metadata.get("swift_extension_label"))
        .and_then(serde_json::Value::as_str)
        .unwrap_or(node.label.as_str())
        .to_owned()
}

fn marked(node: &crate::schema::Node, key: &str) -> bool {
    node.metadata
        .as_ref()
        .and_then(|metadata| metadata.get(key))
        .and_then(serde_json::Value::as_bool)
        == Some(true)
}

fn strip_marks(corpus: &mut FileExtraction) {
    for node in &mut corpus.nodes {
        let Some(metadata) = node.metadata.as_mut() else {
            continue;
        };
        metadata.remove("swift_extension");
        metadata.remove("swift_extension_label");
        metadata.remove("swift_protocol");
        if metadata.is_empty() {
            node.metadata = None;
        }
    }
}
