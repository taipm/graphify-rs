// Ported from graphify/extract.py:1176-1255 and graphify/extractors/resolution.py:2043-2141

use std::collections::{HashMap, HashSet};
use std::path::Path;

use crate::resolve::paths::language;
use crate::schema::{Confidence, Edge, FileExtraction};
use crate::typescript::paths::resolve_specifier;

pub fn bind(root: &Path, corpus: &mut FileExtraction) {
    rebind_modules(root, corpus);
    rebind_symbols(corpus);
    default_member_calls(corpus);
}

fn rebind_modules(root: &Path, corpus: &mut FileExtraction) {
    let files = file_ids(corpus);
    for edge in &mut corpus.edges {
        if language(&edge.source_file).is_none()
            || !matches!(
                edge.relation.as_str(),
                "imports_from" | "imports" | "re_exports"
            )
        {
            continue;
        }
        if edge.relation != "imports_from" {
            continue;
        }
        let Some(specifier) = edge.local_alias.clone() else {
            continue;
        };
        if let Some(target) = resolve_specifier(root, &edge.source_file, &specifier)
            && let Some(id) = files.get(&target)
        {
            edge.target.clone_from(id);
        }
    }
}

fn rebind_symbols(corpus: &mut FileExtraction) {
    let by_file_label: HashMap<(String, String), String> = corpus
        .nodes
        .iter()
        .filter(|node| !node.source_file.is_empty())
        .map(|node| {
            (
                (
                    node.source_file.clone(),
                    node.label
                        .trim_end_matches("()")
                        .trim_start_matches('.')
                        .to_owned(),
                ),
                node.id.clone(),
            )
        })
        .collect();
    let file_of: HashMap<String, String> = corpus
        .nodes
        .iter()
        .map(|node| (node.id.clone(), node.source_file.clone()))
        .collect();
    let module_targets: HashMap<(String, String), String> = corpus
        .edges
        .iter()
        .filter(|edge| edge.relation == "imports_from")
        .filter_map(|edge| {
            Some((
                (edge.source.clone(), edge.source_location.clone()?),
                file_of.get(&edge.target)?.clone(),
            ))
        })
        .collect();
    for edge in &mut corpus.edges {
        if !matches!(edge.relation.as_str(), "imports" | "re_exports") {
            continue;
        }
        let Some(name) = edge.local_alias.clone() else {
            continue;
        };
        let Some(location) = edge.source_location.clone() else {
            continue;
        };
        let Some(target_file) = module_targets.get(&(edge.source.clone(), location)) else {
            continue;
        };
        if let Some(id) = by_file_label.get(&(target_file.clone(), name)) {
            edge.target.clone_from(id);
        }
    }
    bind_default_imports(corpus, &by_file_label);
}

fn bind_default_imports(
    corpus: &mut FileExtraction,
    by_file_label: &HashMap<(String, String), String>,
) {
    let mut added = Vec::new();
    for node in &corpus.nodes {
        let Some(map) = node
            .metadata
            .as_ref()
            .and_then(|metadata| metadata.get("ts_default_imports"))
            .and_then(|value| value.as_object())
        else {
            continue;
        };
        for target in map.values().filter_map(|value| value.as_str()) {
            let export = corpus.nodes.iter().find_map(|other| {
                (other.source_file == target)
                    .then(|| {
                        other
                            .metadata
                            .as_ref()?
                            .get("ts_default_export")?
                            .as_str()
                            .map(str::to_owned)
                    })
                    .flatten()
            });
            let Some(export) = export else {
                continue;
            };
            let Some(id) = by_file_label.get(&(target.to_owned(), export)) else {
                continue;
            };
            if corpus.edges.iter().any(|edge| {
                edge.source == node.id && edge.target == *id && edge.relation == "imports"
            }) {
                continue;
            }
            let location = corpus.edges.iter().find_map(|edge| {
                (edge.source == node.id
                    && edge.relation == "imports_from"
                    && corpus
                        .nodes
                        .iter()
                        .any(|other| other.id == edge.target && other.source_file == target))
                .then(|| edge.source_location.clone())
                .flatten()
            });
            added.push(Edge {
                source: node.id.clone(),
                target: id.clone(),
                relation: "imports".to_owned(),
                context: Some("import".to_owned()),
                source_file: node.source_file.clone(),
                source_location: location.or(Some("L1".to_owned())),
                weight: Some(1.0),
                confidence_score: Some(1.0),
                ..Edge::default()
            });
        }
    }
    corpus.edges.extend(added);
}

fn default_member_calls(corpus: &mut FileExtraction) {
    let defaults = default_maps(corpus);
    let methods = method_index(corpus);
    let existing: HashSet<(String, String)> = corpus
        .edges
        .iter()
        .filter(|edge| edge.relation == "calls")
        .map(|edge| (edge.source.clone(), edge.target.clone()))
        .collect();
    let mut added = Vec::new();
    for call in &corpus.raw_calls {
        if !call.is_member_call {
            continue;
        }
        let Some(receiver) = call.receiver.as_deref() else {
            continue;
        };
        let Some(target_file) = defaults
            .imports
            .get(&(call.source_file.clone(), receiver.to_owned()))
        else {
            continue;
        };
        let Some(export_name) = defaults.exports.get(target_file) else {
            continue;
        };
        let Some(type_id) = defaults
            .types
            .get(&(target_file.clone(), export_name.clone()))
        else {
            continue;
        };
        let Some(method) = methods.get(&(type_id.clone(), call.callee.clone())) else {
            continue;
        };
        if existing.contains(&(call.caller_nid.clone(), method.clone())) {
            continue;
        }
        added.push(call_edge(call, method, Confidence::Extracted));
    }
    corpus.edges.extend(added);
}

struct Defaults {
    imports: HashMap<(String, String), String>,
    exports: HashMap<String, String>,
    types: HashMap<(String, String), String>,
}

fn default_maps(corpus: &FileExtraction) -> Defaults {
    let mut imports = HashMap::new();
    let mut exports = HashMap::new();
    let mut types = HashMap::new();
    for node in &corpus.nodes {
        if let Some(metadata) = &node.metadata {
            if let Some(name) = metadata
                .get("ts_default_export")
                .and_then(|value| value.as_str())
            {
                exports.insert(node.source_file.clone(), name.to_owned());
            }
            if let Some(map) = metadata
                .get("ts_default_imports")
                .and_then(|value| value.as_object())
            {
                for (local, target) in map {
                    if let Some(target) = target.as_str() {
                        imports
                            .insert((node.source_file.clone(), local.clone()), target.to_owned());
                    }
                }
            }
        }
        if node.callable_class {
            types.insert(
                (node.source_file.clone(), node.label.clone()),
                node.id.clone(),
            );
        }
    }
    Defaults {
        imports,
        exports,
        types,
    }
}

fn method_index(corpus: &FileExtraction) -> HashMap<(String, String), String> {
    let labels: HashMap<&str, &str> = corpus
        .nodes
        .iter()
        .map(|node| (node.id.as_str(), node.label.as_str()))
        .collect();
    let mut methods = HashMap::new();
    for edge in corpus.edges.iter().filter(|edge| edge.relation == "method") {
        if let Some(label) = labels.get(edge.target.as_str()) {
            let name = label.trim_end_matches("()").trim_start_matches('.');
            methods.insert((edge.source.clone(), name.to_owned()), edge.target.clone());
        }
    }
    methods
}

fn file_ids(corpus: &FileExtraction) -> HashMap<String, String> {
    corpus
        .nodes
        .iter()
        .filter(|node| {
            !node.source_file.is_empty()
                && node.label == crate::resolve::paths::file_name(&node.source_file)
        })
        .map(|node| (node.source_file.clone(), node.id.clone()))
        .collect()
}

fn call_edge(call: &crate::schema::RawCall, target: &str, confidence: Confidence) -> Edge {
    Edge {
        source: call.caller_nid.clone(),
        target: target.to_owned(),
        relation: "calls".to_owned(),
        context: Some("call".to_owned()),
        confidence,
        confidence_score: Some(if confidence == Confidence::Inferred {
            0.85
        } else {
            1.0
        }),
        source_file: call.source_file.clone(),
        source_location: call.source_location.clone(),
        weight: Some(1.0),
        ..Edge::default()
    }
}
