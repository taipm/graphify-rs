// Ported from graphify/build.py:2448-2600

use std::collections::{HashMap, HashSet};

use crate::build::fold_evidence;
use crate::schema::{Confidence, Edge, Evidence, FileExtraction};

const GENERIC: [&str; 3] = ["references", "uses", "mentions"];
const STRUCTURAL: [&str; 2] = ["method", "contains"];
const USAGE: [&str; 5] = [
    "calls",
    "indirect_call",
    "instantiates",
    "uses_static_prop",
    "references_constant",
];

pub fn collapse(corpus: &mut FileExtraction) {
    let blood: HashSet<String> = corpus
        .nodes
        .iter()
        .filter(|node| node.source_file.ends_with(".blood"))
        .map(|node| node.id.clone())
        .collect();
    if blood.is_empty() {
        return;
    }
    let mut edges = std::mem::take(&mut corpus.edges);
    edges.sort_by(|a, b| {
        a.source
            .cmp(&b.source)
            .then_with(|| a.target.cmp(&b.target))
            .then_with(|| a.relation.cmp(&b.relation))
    });
    let mut kept: Vec<Edge> = Vec::new();
    let mut index: HashMap<(String, String), usize> = HashMap::new();
    for edge in edges {
        if edge.source == edge.target
            && matches!(
                edge.relation.as_str(),
                "imports" | "imports_from" | "re_exports"
            )
        {
            continue;
        }
        let blood_pair = blood.contains(&edge.source) || blood.contains(&edge.target);
        if !blood_pair {
            kept.push(edge);
            continue;
        }
        let pair = undirected(&edge.source, &edge.target);
        let Some(&slot) = index.get(&pair) else {
            index.insert(pair, kept.len());
            kept.push(edge);
            continue;
        };
        merge(&mut kept[slot], edge);
    }
    corpus.edges = kept;
}

fn undirected(source: &str, target: &str) -> (String, String) {
    if source <= target {
        (source.to_owned(), target.to_owned())
    } else {
        (target.to_owned(), source.to_owned())
    }
}

fn merge(existing: &mut Edge, incoming: Edge) {
    let reverse = existing.source == incoming.target && existing.target == incoming.source;
    if reverse && existing.relation == incoming.relation {
        fold_into(existing, &incoming);
        return;
    }
    if reverse
        && STRUCTURAL.contains(&existing.relation.as_str())
        && USAGE.contains(&incoming.relation.as_str())
    {
        return;
    }
    if GENERIC.contains(&incoming.relation.as_str())
        && !GENERIC.contains(&existing.relation.as_str())
    {
        return;
    }
    if incoming.relation == "imports" && existing.relation == "calls" {
        return;
    }
    if existing.relation == incoming.relation && keep_existing(existing, &incoming) {
        fold_into(existing, &incoming);
        return;
    }
    let mut winner = incoming;
    if existing.relation == winner.relation {
        fold_into(&mut winner, existing);
    }
    *existing = winner;
}

fn keep_existing(existing: &Edge, incoming: &Edge) -> bool {
    let existing_rank = rank(existing.confidence);
    let incoming_rank = rank(incoming.confidence);
    if existing_rank != incoming_rank {
        return existing_rank > incoming_rank;
    }
    if existing.source_location.is_some() && incoming.source_location.is_none() {
        return true;
    }
    matches!(
        (existing.confidence_score, incoming.confidence_score),
        (Some(left), Some(right)) if left > right
    )
}

fn rank(confidence: Confidence) -> u8 {
    match confidence {
        Confidence::Extracted => 3,
        Confidence::Inferred => 2,
        Confidence::Ambiguous => 1,
    }
}

fn fold_into(winner: &mut Edge, loser: &Edge) {
    fold_evidence(
        winner,
        std::iter::once(evidence(loser)).chain(loser.also_seen.clone()),
    );
}

fn evidence(edge: &Edge) -> Evidence {
    Evidence {
        confidence: edge.confidence,
        confidence_score: edge.confidence_score,
        source_file: edge.source_file.clone(),
        source_location: edge.source_location.clone(),
    }
}
