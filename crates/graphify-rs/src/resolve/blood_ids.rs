// Ported from graphify/extract.py:14996-15045

use std::collections::HashMap;
use std::sync::Arc;

use crate::ids::{file_stem, make_id};
use crate::schema::FileExtraction;

pub fn remap_file_ids(corpus: &mut FileExtraction) {
    let mut remap = HashMap::new();
    for node in &corpus.nodes {
        if !node.source_file.ends_with(".blood") {
            continue;
        }
        let label = node
            .source_file
            .rsplit('/')
            .next()
            .unwrap_or(node.source_file.as_ref());
        if node.label.as_ref() != label {
            continue;
        }
        let old = make_id(&[&node.source_file]);
        if node.id.as_ref() != old {
            continue;
        }
        let new = make_id(&[&file_stem(&node.source_file)]);
        if new != old {
            remap.insert(old, new);
        }
    }
    if remap.is_empty() {
        return;
    }
    for node in &mut corpus.nodes {
        if let Some(new) = remap.get(node.id.as_ref()) {
            node.id = Arc::from(new.as_str());
        }
    }
    for edge in &mut corpus.edges {
        if let Some(new) = remap.get(edge.source.as_ref()) {
            edge.source = Arc::from(new.as_str());
        }
        if let Some(new) = remap.get(edge.target.as_ref()) {
            edge.target = Arc::from(new.as_str());
        }
    }
    for raw in &mut corpus.raw_calls {
        if let Some(new) = remap.get(raw.caller_nid.as_ref()) {
            raw.caller_nid = Arc::from(new.as_str());
        }
    }
}
