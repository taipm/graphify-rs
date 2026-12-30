// Ported from graphify/swift_dispatch.py:1-46 and graphify/interface_dispatch.py:40-120

use std::collections::HashMap;

use crate::schema::{Confidence, Edge, FileExtraction};

pub fn resolve(corpus: &mut FileExtraction) {
    let mut methods: HashMap<String, Vec<(String, String)>> = HashMap::new();
    for edge in corpus.edges.iter().filter(|edge| edge.relation == "method") {
        let Some(method) = corpus.nodes.iter().find(|node| node.id == edge.target) else {
            continue;
        };
        if !method.source_file.ends_with(".swift") {
            continue;
        }
        let name = method
            .label
            .trim_start_matches('.')
            .trim_end_matches("()")
            .to_owned();
        methods
            .entry(edge.source.clone())
            .or_default()
            .push((name, method.id.clone()));
    }
    let implements: Vec<(String, String, String)> = corpus
        .edges
        .iter()
        .filter(|edge| edge.relation == "implements" || edge.relation == "inherits")
        .filter(|edge| edge.source_file.ends_with(".swift"))
        .map(|edge| {
            (
                edge.source.clone(),
                edge.target.clone(),
                edge.source_file.clone(),
            )
        })
        .collect();
    let mut edges = Vec::new();
    for (implementer, protocol, source_file) in implements {
        let Some(required) = methods.get(&protocol) else {
            continue;
        };
        let Some(owned) = methods.get(&implementer) else {
            continue;
        };
        for (name, requirement) in required {
            let matches: Vec<&String> = owned
                .iter()
                .filter(|(owned_name, _)| owned_name == name)
                .map(|(_, id)| id)
                .collect();
            let [target] = matches.as_slice() else {
                continue;
            };
            edges.push(Edge {
                source: requirement.clone(),
                target: (*target).clone(),
                relation: "dispatches_to".to_owned(),
                context: Some("call".to_owned()),
                confidence: Confidence::Inferred,
                confidence_score: Some(0.85),
                source_file: source_file.clone(),
                source_location: corpus
                    .nodes
                    .iter()
                    .find(|node| node.id == implementer)
                    .and_then(|node| node.source_location.clone()),
                weight: Some(1.0),
                ..Edge::default()
            });
        }
    }
    corpus.edges.extend(edges);
}
