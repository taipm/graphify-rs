// Ported from graphify/extractors/resolution.py:1207-1436

use std::collections::{BTreeSet, HashMap};

use crate::ids::{make_id, short_salt};
use crate::schema::{FileExtraction, Node};

type SourceKey = (String, String);

pub fn disambiguate(corpus: &mut FileExtraction) {
    let salted = salted_ids(&corpus.nodes);
    if salted.is_empty() {
        return;
    }
    for node in &mut corpus.nodes {
        let key = (node.id.to_string(), origin(node).to_owned());
        if let Some(id) = salted.get(&key) {
            node.id = std::sync::Arc::from(id.as_str());
        }
    }
    let rewrite = |id: &mut std::sync::Arc<str>, source_file: &str| {
        if let Some(salted) = salted.get(&(id.to_string(), source_file.to_owned())) {
            *id = std::sync::Arc::from(salted.as_str());
        }
    };
    for edge in &mut corpus.edges {
        rewrite(&mut edge.source, &edge.source_file);
        rewrite(&mut edge.target, &edge.source_file);
    }
    for raw_call in &mut corpus.raw_calls {
        rewrite(&mut raw_call.caller_nid, &raw_call.source_file);
    }
}

fn origin(node: &Node) -> &str {
    if node.source_file.is_empty() {
        node.origin_file.as_deref().unwrap_or_default()
    } else {
        &node.source_file
    }
}

fn salted_ids(nodes: &[Node]) -> HashMap<SourceKey, String> {
    let mut sources_by_id: HashMap<&str, BTreeSet<&str>> = HashMap::new();
    for node in nodes {
        if node.node_type.as_deref() == Some("module") {
            continue;
        }
        sources_by_id
            .entry(&node.id)
            .or_default()
            .insert(origin(node));
    }
    let mut salted = HashMap::new();
    for (id, sources) in sources_by_id {
        if sources.len() < 2 {
            continue;
        }
        let candidates: Vec<(&str, String)> = sources
            .into_iter()
            .filter(|source| !source.is_empty())
            .map(|source| (source, make_id(&[source, id])))
            .collect();
        let mut uses: HashMap<&str, usize> = HashMap::new();
        for (_, candidate) in &candidates {
            *uses.entry(candidate).or_default() += 1;
        }
        for (source, candidate) in &candidates {
            let unique = uses.get(candidate.as_str()) == Some(&1);
            let salted_id = if unique {
                candidate.clone()
            } else {
                make_id(&[source, id, &short_salt(source)])
            };
            salted.insert((id.to_owned(), (*source).to_owned()), salted_id);
        }
    }
    salted
}
