// Ported from graphify/swift_dispatch.py:1-46 and graphify/interface_dispatch.py:40-265

use std::collections::{HashMap, HashSet};

use crate::schema::{Confidence, Edge, FileExtraction, Node};

pub fn resolve(corpus: &mut FileExtraction) {
    let node_by_id: HashMap<&str, &Node> = corpus
        .nodes
        .iter()
        .map(|node| (node.id.as_str(), node))
        .collect();
    let mut implementers: HashMap<String, HashSet<String>> = HashMap::new();
    let mut methods_of: HashMap<String, HashMap<String, HashSet<String>>> = HashMap::new();
    for edge in &corpus.edges {
        if edge.relation == "implements" {
            implementers
                .entry(edge.target.clone())
                .or_default()
                .insert(edge.source.clone());
        } else if edge.relation == "method" {
            let Some(method) = node_by_id.get(edge.target.as_str()) else {
                continue;
            };
            if !declared_in_swift(method) {
                continue;
            }
            if method
                .metadata
                .as_ref()
                .and_then(|metadata| metadata.get("kind"))
                .and_then(serde_json::Value::as_str)
                == Some("constructor")
            {
                continue;
            }
            let name = method_label(method);
            if !name.is_empty() {
                methods_of
                    .entry(edge.source.clone())
                    .or_default()
                    .entry(name)
                    .or_default()
                    .insert(edge.target.clone());
            }
        }
    }
    if implementers.is_empty() || methods_of.is_empty() {
        strip_internal(corpus);
        return;
    }
    let mut existing: HashSet<(String, String)> = corpus
        .edges
        .iter()
        .filter(|edge| edge.relation == "dispatches_to")
        .map(|edge| (edge.source.clone(), edge.target.clone()))
        .collect();
    let mut new_edges = Vec::new();
    for (protocol, impls) in implementers {
        let Some(protocol_node) = node_by_id.get(protocol.as_str()).copied() else {
            continue;
        };
        if !declared_in_swift(protocol_node) {
            continue;
        }
        let Some(protocol_methods) = methods_of.get(&protocol) else {
            continue;
        };
        let gated: Vec<(&str, &Node)> = impls
            .iter()
            .filter_map(|id| {
                node_by_id
                    .get(id.as_str())
                    .copied()
                    .filter(|node| declared_in_swift(node))
                    .map(|node| (id.as_str(), node))
            })
            .collect();
        if gated.is_empty() {
            continue;
        }
        let score = dispatch_score(gated.len());
        for (impl_id, impl_node) in gated {
            let Some(impl_methods) = methods_of.get(impl_id) else {
                continue;
            };
            for (name, declared) in protocol_methods {
                let Some(candidates) = impl_methods.get(name) else {
                    continue;
                };
                if declared.len() != 1 || candidates.len() != 1 {
                    continue;
                }
                let Some(source) = declared.iter().next() else {
                    continue;
                };
                let Some(target) = candidates.iter().next() else {
                    continue;
                };
                if source == target || !existing.insert((source.clone(), target.clone())) {
                    continue;
                }
                new_edges.push(Edge {
                    source: source.clone(),
                    target: target.clone(),
                    relation: "dispatches_to".to_owned(),
                    context: Some("call".to_owned()),
                    confidence: Confidence::Inferred,
                    confidence_score: Some(score),
                    source_file: impl_node.source_file.clone(),
                    source_location: impl_node.source_location.clone(),
                    weight: Some(1.0),
                    ..Edge::default()
                });
            }
        }
    }
    corpus.edges.extend(new_edges);
    strip_internal(corpus);
}

fn declared_in_swift(node: &Node) -> bool {
    node.source_file.to_ascii_lowercase().ends_with(".swift")
}

fn method_label(node: &Node) -> String {
    node.label
        .trim()
        .trim_start_matches('.')
        .split('(')
        .next()
        .unwrap_or("")
        .to_owned()
}

fn dispatch_score(count: usize) -> f64 {
    match count {
        1 => 0.85,
        2 => 0.75,
        _ => 0.65,
    }
}

fn strip_internal(corpus: &mut FileExtraction) {
    for node in &mut corpus.nodes {
        if let Some(metadata) = node.metadata.as_mut() {
            metadata.remove("swift_type_table");
            metadata.remove("swift_factory");
            metadata.remove("swift_extension");
            if metadata.is_empty() {
                node.metadata = None;
            }
        }
    }
}
