// Ported from graphify/build.py:246-264 and graphify/build.py:2516-2600

use std::collections::HashMap;

use crate::schema::{Confidence, Edge, FileExtraction};
use crate::typescript::is_js_ts;

const GENERIC: [&str; 3] = ["references", "uses", "mentions"];
const STRUCTURAL: [&str; 2] = ["method", "contains"];
const USAGE: [&str; 4] = ["calls", "indirect_call", "references", "uses"];

pub fn collapse(corpus: &mut FileExtraction) {
    stable_sort(&mut corpus.edges);
    let mut kept: Vec<Edge> = Vec::new();
    let mut index: HashMap<(String, String), usize> = HashMap::new();
    for edge in corpus.edges.drain(..) {
        if !ts_edge(&edge) {
            kept.push(edge);
            continue;
        }
        let key = pair(&edge);
        let Some(&slot) = index.get(&key) else {
            index.insert(key, kept.len());
            kept.push(edge);
            continue;
        };
        if !ts_edge(&kept[slot]) {
            kept.push(edge);
            continue;
        }
        let same = edge.source == kept[slot].source
            && edge.target == kept[slot].target
            && edge.relation == kept[slot].relation;
        if wins(&edge, &kept[slot]) {
            let context = edge.context.clone().or_else(|| kept[slot].context.clone());
            let previous = kept[slot].clone();
            kept[slot] = edge;
            kept[slot].context = context;
            if same {
                crate::build::fold_evidence(
                    &mut kept[slot],
                    std::iter::once(evidence(&previous)).chain(previous.also_seen),
                );
            }
        } else {
            if kept[slot].context.is_none() {
                kept[slot].context = edge.context.clone();
            }
            if same {
                crate::build::fold_evidence(
                    &mut kept[slot],
                    std::iter::once(evidence(&edge)).chain(edge.also_seen),
                );
            }
        }
    }
    corpus.edges = kept;
    let spoken: std::collections::HashSet<(String, String)> = corpus
        .edges
        .iter()
        .filter(|edge| edge.relation != "contains".into())
        .map(pair)
        .collect();
    let functions: std::collections::HashSet<&str> = corpus
        .nodes
        .iter()
        .filter(|node| node.label.ends_with("()"))
        .map(|node| node.id.as_ref())
        .collect();
    corpus.edges.retain(|edge| {
        !(edge.relation == "contains".into()
            && ts_edge(edge)
            && functions.contains(edge.source.as_ref())
            && spoken.contains(&pair(edge)))
    });
}

fn stable_sort(edges: &mut Vec<Edge>) {
    use rayon::prelude::*;
    let mut keyed: Vec<(usize, Edge)> = std::mem::take(edges).into_iter().enumerate().collect();
    keyed.par_sort_by(|left, right| {
        left.1
            .source
            .cmp(&right.1.source)
            .then_with(|| left.1.target.cmp(&right.1.target))
            .then_with(|| left.1.relation.cmp(&right.1.relation))
            .then_with(|| left.0.cmp(&right.0))
    });
    edges.extend(keyed.into_iter().map(|(_, edge)| edge));
}

fn evidence(edge: &Edge) -> crate::schema::Evidence {
    crate::schema::Evidence {
        confidence: edge.confidence,
        confidence_score: edge.confidence_score,
        source_file: edge.source_file.to_string(),
        source_location: edge.source_location.clone(),
    }
}

fn ts_edge(edge: &Edge) -> bool {
    is_js_ts(&edge.source_file)
        || edge.source_file.ends_with("package.json")
        || edge.source_file.ends_with("tsconfig.json")
        || edge.source_file.ends_with("jsconfig.json")
}

fn pair(edge: &Edge) -> (String, String) {
    if edge.source <= edge.target {
        (edge.source.to_string(), edge.target.to_string())
    } else {
        (edge.target.to_string(), edge.source.to_string())
    }
}

fn wins(incoming: &Edge, existing: &Edge) -> bool {
    let call_pair = matches!(
        (incoming.relation.as_ref(), existing.relation.as_ref()),
        ("calls", "indirect_call") | ("indirect_call", "calls")
    );
    if call_pair && incoming.source == existing.source && incoming.target == existing.target {
        return location_key(incoming) < location_key(existing);
    }
    let reverse = incoming.source == existing.target && incoming.target == existing.source;
    if reverse
        && STRUCTURAL.contains(&existing.relation.as_ref())
        && USAGE.contains(&incoming.relation.as_ref())
    {
        return false;
    }
    if GENERIC.contains(&incoming.relation.as_ref())
        && !GENERIC.contains(&existing.relation.as_ref())
    {
        return false;
    }
    if incoming.relation.as_ref() == "imports" && existing.relation.as_ref() == "calls" {
        return false;
    }
    if incoming.target.starts_with("ref_")
        && incoming.relation == "re_exports".into()
        && existing.relation == "imports_from".into()
    {
        return false;
    }
    if incoming.target.starts_with("ref_")
        && incoming.relation == "imports_from".into()
        && existing.relation == "re_exports".into()
    {
        return true;
    }
    if reverse && incoming.relation == existing.relation {
        return false;
    }
    if incoming.relation == existing.relation {
        if rank(incoming.confidence) != rank(existing.confidence) {
            return rank(incoming.confidence) > rank(existing.confidence);
        }
        return location_key(incoming) < location_key(existing);
    }
    true
}

fn location_key(edge: &Edge) -> (u32, &str) {
    let line = edge
        .source_location
        .as_deref()
        .and_then(|loc| loc.strip_prefix('L'))
        .and_then(|loc| loc.parse().ok())
        .unwrap_or(u32::MAX);
    (line, edge.source_file.as_ref())
}

fn rank(confidence: Confidence) -> u8 {
    match confidence {
        Confidence::Extracted => 3,
        Confidence::Inferred => 2,
        Confidence::Ambiguous => 1,
    }
}
