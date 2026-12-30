// Ported from graphify/extract.py:6151-6249

use std::collections::{HashMap, HashSet};

use crate::schema::FileExtraction;

pub fn merge(corpus: &mut FileExtraction) {
    let extensions: HashSet<String> = corpus
        .nodes
        .iter()
        .filter(|node| marked(node, "swift_extension"))
        .map(|node| node.id.to_string())
        .collect();
    if extensions.is_empty() {
        collapse_shadowed_contains(corpus);
        strip_marks(corpus);
        return;
    }
    let contained: HashSet<&str> = corpus
        .edges
        .iter()
        .filter(|edge| edge.relation.as_ref() == "contains")
        .map(|edge| edge.target.as_ref())
        .collect();
    let mut canonical: HashMap<String, Vec<String>> = HashMap::new();
    for node in &corpus.nodes {
        if extensions.contains(node.id.as_ref()) || node.source_file.is_empty() {
            continue;
        }
        if !node.source_file.ends_with(".swift") || !contained.contains(node.id.as_ref()) {
            continue;
        }
        if node.label.contains('.')
            || crate::builtins::LANGUAGE_GLOBALS.contains(&node.label.as_ref())
        {
            continue;
        }
        canonical
            .entry(node.label.to_string())
            .or_default()
            .push(node.id.to_string());
    }
    let mut rewrite = HashMap::new();
    for node in &corpus.nodes {
        if !extensions.contains(node.id.as_ref()) {
            continue;
        }
        let label = extension_label(node);
        if let Some(ids) = canonical.get(&label)
            && let [target] = ids.as_slice()
        {
            rewrite.insert(node.id.to_string(), target.clone());
        }
    }
    if rewrite.is_empty() {
        collapse_shadowed_contains(corpus);
        strip_marks(corpus);
        return;
    }
    use rayon::prelude::*;
    let edges: Vec<Option<crate::schema::Edge>> = corpus
        .edges
        .par_iter()
        .map(|edge| {
            let mut edge = edge.clone();
            let rewritten = rewrite.contains_key(edge.source.as_ref())
                || rewrite.contains_key(edge.target.as_ref());
            if let Some(target) = rewrite.get(edge.source.as_ref()) {
                edge.source = target.as_str().into();
            }
            if let Some(target) = rewrite.get(edge.target.as_ref()) {
                edge.target = target.as_str().into();
            }
            if rewritten && edge.source == edge.target {
                None
            } else {
                Some(edge)
            }
        })
        .collect();
    corpus.edges = edges.into_iter().flatten().collect();
    corpus
        .nodes
        .retain(|node| !rewrite.contains_key(node.id.as_ref()));
    collapse_shadowed_contains(corpus);
    strip_marks(corpus);
}

fn collapse_shadowed_contains(corpus: &mut FileExtraction) {
    let methods: HashSet<(String, String)> = corpus
        .edges
        .iter()
        .filter(|edge| edge.relation.as_ref() == "method")
        .map(|edge| (edge.source.to_string(), edge.target.to_string()))
        .collect();
    corpus.edges.retain(|edge| {
        edge.relation.as_ref() != "contains"
            || !methods.contains(&(edge.source.to_string(), edge.target.to_string()))
    });
}

fn extension_label(node: &crate::schema::Node) -> String {
    node.metadata
        .as_ref()
        .and_then(|metadata| metadata.get("swift_extension_label"))
        .and_then(serde_json::Value::as_str)
        .unwrap_or(node.label.as_ref())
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
    use rayon::prelude::*;
    corpus.nodes.par_iter_mut().for_each(|node| {
        let Some(metadata) = node.metadata.as_mut() else {
            return;
        };
        metadata.remove("swift_extension");
        metadata.remove("swift_extension_label");
        metadata.remove("swift_protocol");
        if metadata.is_empty() {
            node.metadata = None;
        }
    });
}
