// Ported from graphify/extract.py:6636-6859

use std::collections::HashMap;

use crate::schema::{Confidence, Edge, FileExtraction};

pub fn resolve(corpus: &mut FileExtraction) {
    let methods: HashMap<(String, String), String> = corpus
        .edges
        .iter()
        .filter(|edge| edge.relation == "method")
        .filter_map(|edge| {
            let method = corpus.nodes.iter().find(|node| node.id == edge.target)?;
            let owner = corpus.nodes.iter().find(|node| node.id == edge.source)?;
            let name = method.label.trim_start_matches('.').trim_end_matches("()");
            Some(((owner.label.clone(), name.to_owned()), method.id.clone()))
        })
        .collect();
    let mut edges = Vec::new();
    for raw in &corpus.raw_calls {
        if !raw.is_member_call || !raw.source_file.ends_with(".swift") {
            continue;
        }
        let Some(owner) = raw.receiver_type.clone() else {
            continue;
        };
        let Some(target) = methods.get(&(owner, raw.callee.clone())) else {
            continue;
        };
        edges.push(Edge {
            source: raw.caller_nid.clone(),
            target: target.clone(),
            relation: "calls".to_owned(),
            context: Some("call".to_owned()),
            confidence: Confidence::Inferred,
            confidence_score: Some(0.85),
            source_file: raw.source_file.clone(),
            source_location: raw.source_location.clone(),
            weight: Some(1.0),
            ..Edge::default()
        });
    }
    corpus.edges.extend(edges);
    let files: std::collections::HashMap<String, String> = corpus
        .nodes
        .iter()
        .map(|node| (node.id.clone(), node.source_file.clone()))
        .collect();
    for edge in &mut corpus.edges {
        if edge.relation != "calls" || !edge.source_file.ends_with(".swift") {
            continue;
        }
        let same_file = files
            .get(&edge.source)
            .zip(files.get(&edge.target))
            .is_some_and(|(left, right)| !left.is_empty() && left == right);
        if same_file {
            edge.confidence = crate::schema::Confidence::Extracted;
            edge.confidence_score = Some(1.0);
        }
    }
}
