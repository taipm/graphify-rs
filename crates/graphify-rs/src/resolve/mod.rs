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
pub(crate) mod ts_members;
pub(crate) mod ts_ops;
pub(crate) mod ts_parse;
mod ts_props;
mod ts_reexport;
mod ts_resolve_index;
mod typescript;

use std::collections::HashSet;
use std::path::Path;

use crate::resolve::crates::Crates;
use crate::schema::{FileExtraction, Origin, RustUseKind};

pub fn resolve(root: &Path, extractions: Vec<FileExtraction>) -> FileExtraction {
    let merge_started = std::time::Instant::now();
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
    ts_ops::phase("merge", merge_started);
    let started = std::time::Instant::now();
    corpus.intern_strings();
    ts_ops::phase("intern", started);
    let started = std::time::Instant::now();
    let crates = Crates::new(root, &corpus.nodes);
    ts_ops::phase("crates", started);

    let started = std::time::Instant::now();
    blood_ids::remap_file_ids(&mut corpus);
    ts_ops::phase("blood_ids", started);
    let started = std::time::Instant::now();
    collisions::disambiguate(&mut corpus);
    ts_ops::phase("collisions", started);
    let started = std::time::Instant::now();
    let stubs = stubs::collect(&corpus);
    ts_ops::phase("stubs_collect", started);
    let started = std::time::Instant::now();
    modules::bind_imports(&mut corpus, &crates);
    ts_ops::phase("modules", started);
    let started = std::time::Instant::now();
    stubs::rewire(&mut corpus, &stubs, &crates, root);
    ts_ops::phase("stubs_rewire", started);
    let started = std::time::Instant::now();
    py_imports::bind(root, &mut corpus);
    ts_ops::phase("py_imports", started);
    if crate::experimental_ts() {
        let started = std::time::Instant::now();
        ts_imports::bind(root, &mut corpus);
        ts_ops::phase("ts_imports", started);
        let started = std::time::Instant::now();
        ts_calls::resolve(root, &mut corpus);
        ts_ops::phase("ts_calls", started);
    }
    let started = std::time::Instant::now();
    calls::resolve(&mut corpus, &crates);
    ts_ops::phase("calls", started);
    let started = std::time::Instant::now();
    py_uses::resolve(root, &mut corpus);
    ts_ops::phase("py_uses", started);
    let started = std::time::Instant::now();
    let resolved = members::resolve(&corpus);
    corpus.edges.extend(resolved);
    ts_ops::phase("members", started);
    let started = std::time::Instant::now();
    let resolved = associated::resolve(&corpus, &crates);
    corpus.edges.extend(resolved);
    ts_ops::phase("associated", started);
    let started = std::time::Instant::now();
    python::resolve(root, &mut corpus);
    ts_ops::phase("python", started);
    if crate::experimental_ts() {
        let started = std::time::Instant::now();
        typescript::resolve(root, &mut corpus);
        ts_ops::phase("ts_members", started);
    }
    let started = std::time::Instant::now();
    blood_dispatch::resolve(&mut corpus);
    ts_ops::phase("blood_dispatch", started);
    let started = std::time::Instant::now();
    blood_collapse::collapse(&mut corpus);
    ts_ops::phase("blood_collapse", started);
    let started = std::time::Instant::now();
    swift_merge::merge(&mut corpus);
    ts_ops::phase("swift_merge", started);
    let started = std::time::Instant::now();
    swift_members::resolve(&mut corpus);
    ts_ops::phase("swift_members", started);
    let started = std::time::Instant::now();
    swift_dispatch::resolve(&mut corpus);
    ts_ops::phase("swift_dispatch", started);

    let started = std::time::Instant::now();
    finish(&mut corpus);
    corpus.intern_strings();
    ts_ops::phase("finish", started);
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
