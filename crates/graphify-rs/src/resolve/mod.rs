// Ported from graphify/extract.py:15595-15695 and graphify/extract.py:16565-16586

mod associated;
mod blood_collapse;
mod blood_dispatch;
mod blood_ids;
mod calls;
mod collisions;
mod crates;
mod members;
mod modules;
mod paths;
mod proximity;
mod py_calls;
mod py_collapse;
mod py_imports;
mod py_members;
mod py_uses;
mod python;
mod scope;
mod stubs;
mod swift_dispatch;
mod swift_members;
mod swift_merge;
mod swift_scope;
mod ts_bind;
mod ts_call_index;
mod ts_calls;
mod ts_collapse;
mod ts_exports;
mod ts_imports;
mod ts_index;
mod ts_lookup;
mod ts_members;
pub(crate) mod ts_ops;
pub(crate) mod ts_parse;
mod ts_reexport;
mod ts_resolve_index;
mod typescript;

use std::collections::HashSet;
use std::path::Path;

use crate::resolve::crates::Crates;
use crate::schema::{FileExtraction, Origin, RustUseKind};

pub fn resolve(root: &Path, extractions: Vec<FileExtraction>) -> FileExtraction {
    let mut corpus = FileExtraction::default();
    let node_cap = extractions.iter().map(|item| item.nodes.len()).sum();
    let edge_cap = extractions.iter().map(|item| item.edges.len()).sum();
    let call_cap = extractions.iter().map(|item| item.raw_calls.len()).sum();
    corpus.nodes.reserve_exact(node_cap);
    corpus.edges.reserve_exact(edge_cap);
    corpus.raw_calls.reserve_exact(call_cap);
    for extraction in extractions {
        let path = extraction
            .nodes
            .iter()
            .find(|node| !node.source_file.is_empty())
            .map(|node| node.source_file.clone());
        corpus.nodes.extend(extraction.nodes);
        corpus.edges.extend(extraction.edges);
        corpus.raw_calls.extend(extraction.raw_calls);
        if let Some(path) = path {
            if !extraction.swift_types.is_empty() {
                corpus.swift_types.extend(
                    extraction
                        .swift_types
                        .into_iter()
                        .map(|(name, ty)| (format!("{path}\u{1f}{name}"), ty)),
                );
            }
            if !extraction.swift_factories.is_empty() {
                corpus.swift_factories.extend(
                    extraction
                        .swift_factories
                        .into_iter()
                        .map(|(name, bind)| (format!("{path}\u{1f}{name}"), bind)),
                );
            }
        }
        corpus.rust_modules.extend(extraction.rust_modules);
        corpus
            .python_unresolved
            .extend(extraction.python_unresolved);
        corpus.python_uses.extend(extraction.python_uses);
    }
    corpus.intern_strings();
    let crates = Crates::new(root, &corpus.nodes);

    blood_ids::remap_file_ids(&mut corpus);
    collisions::disambiguate(&mut corpus);
    let stubs = stubs::collect(&corpus);
    modules::bind_imports(&mut corpus, &crates);
    stubs::rewire(&mut corpus, &stubs, &crates, root);
    py_imports::bind(root, &mut corpus);
    if crate::experimental_ts() {
        ts_imports::bind(root, &mut corpus);
        ts_calls::resolve(root, &mut corpus);
    }
    calls::resolve(&mut corpus, &crates);
    py_uses::resolve(root, &mut corpus);
    let resolved = members::resolve(&corpus);
    corpus.edges.extend(resolved);
    let resolved = associated::resolve(&corpus, &crates);
    corpus.edges.extend(resolved);
    python::resolve(root, &mut corpus);
    if crate::experimental_ts() {
        typescript::resolve(root, &mut corpus);
    }
    blood_dispatch::resolve(&mut corpus);
    blood_collapse::collapse(&mut corpus);
    swift_merge::merge(&mut corpus);
    swift_members::resolve(&mut corpus);
    swift_dispatch::resolve(&mut corpus);

    finish(&mut corpus);
    corpus.intern_strings();
    corpus
}

fn finish(corpus: &mut FileExtraction) {
    corpus.raw_calls.clear();
    corpus.swift_types.clear();
    corpus.swift_factories.clear();
    corpus.edges.retain(|edge| {
        edge.rust_use
            .as_ref()
            .is_none_or(|import| import.kind != RustUseKind::Group)
    });
    let declared: HashSet<&str> = corpus
        .nodes
        .iter()
        .filter(|node| !node.source_file.is_empty())
        .map(|node| node.id.as_ref())
        .collect();
    for edge in &mut corpus.edges {
        edge.origin = Some(Origin::Ast);
        if declared.contains(edge.target.as_ref()) {
            edge.rust_use_path = None;
        }
    }
    for node in &mut corpus.nodes {
        node.origin = Some(Origin::Ast);
    }
}
