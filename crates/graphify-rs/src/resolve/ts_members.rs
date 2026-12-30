// Ported from graphify/extract.py:7501-7986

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
        if !raw.is_member_call || !is_ts(&raw.source_file) {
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
    corpus.edges.retain(|edge| {
        edge.relation != "uses"
            || !(edge.source_file.ends_with(".ts") || edge.source_file.ends_with(".tsx"))
    });
}

fn is_ts(path: &str) -> bool {
    path.ends_with(".ts")
        || path.ends_with(".tsx")
        || path.ends_with(".mts")
        || path.ends_with(".cts")
}
