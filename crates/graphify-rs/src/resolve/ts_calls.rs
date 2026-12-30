// Ported from graphify/extract.py:15779-15820 and graphify/extract.py:16425-16468

use std::collections::{HashMap, HashSet};

use crate::schema::{Confidence, Edge, FileExtraction, RawCall};
use crate::typescript::is_js_ts;

pub fn resolve(corpus: &mut FileExtraction) {
    let pending: Vec<RawCall> = corpus
        .raw_calls
        .iter()
        .filter(|call| is_js_ts(&call.source_file))
        .cloned()
        .collect();
    corpus.raw_calls.retain(|call| !is_js_ts(&call.source_file));
    let by_name = index_names(corpus);
    let imports = import_index(corpus);
    let mut extra = Vec::new();
    for call in pending {
        if call.is_member_call {
            corpus.raw_calls.push(call);
            continue;
        }
        if call.indirect {
            if let Some(edge) = resolve_indirect(&call, &by_name, &imports, corpus) {
                extra.push(edge);
            }
            continue;
        }
        if let Some(edge) = resolve_one(&call, &by_name, &imports, corpus) {
            let site = corpus
                .edges
                .iter()
                .position(|seen| provisional_site(seen, &edge, &call.callee, corpus))
                .map(|index| (false, index))
                .or_else(|| {
                    extra
                        .iter()
                        .position(|seen| provisional_site(seen, &edge, &call.callee, corpus))
                        .map(|index| (true, index))
                })
                .or_else(|| {
                    corpus
                        .edges
                        .iter()
                        .position(|seen| same_call_target(seen, &edge))
                        .map(|index| (false, index))
                })
                .or_else(|| {
                    extra
                        .iter()
                        .position(|seen| same_call_target(seen, &edge))
                        .map(|index| (true, index))
                });
            if let Some((from_extra, index)) = site {
                let previous = if from_extra {
                    &mut extra[index]
                } else {
                    &mut corpus.edges[index]
                };
                previous.target.clone_from(&edge.target);
                crate::build::fold_evidence(
                    previous,
                    std::iter::once(crate::schema::Evidence {
                        confidence: edge.confidence,
                        confidence_score: edge.confidence_score,
                        source_file: edge.source_file.clone(),
                        source_location: edge.source_location.clone(),
                    }),
                );
            } else {
                extra.push(edge);
            }
        }
    }
    corpus.edges.extend(extra);
}

fn provisional_site(seen: &Edge, edge: &Edge, callee: &str, corpus: &FileExtraction) -> bool {
    if seen.relation != "calls"
        || seen.source != edge.source
        || seen.source_location != edge.source_location
        || seen.target == edge.target
    {
        return false;
    }
    seen.target == crate::ids::make_id(&[callee])
        || corpus
            .nodes
            .iter()
            .any(|node| node.id == seen.target && node.label == file_name(&node.source_file))
}

fn same_call_target(seen: &Edge, edge: &Edge) -> bool {
    seen.relation == "calls" && seen.source == edge.source && seen.target == edge.target
}

fn resolve_one(
    call: &RawCall,
    by_name: &HashMap<String, Vec<usize>>,
    imports: &HashSet<(String, String)>,
    corpus: &FileExtraction,
) -> Option<Edge> {
    let candidates = by_name.get(&call.callee)?;
    let methods: HashSet<&str> = corpus
        .edges
        .iter()
        .filter(|edge| edge.relation == "method")
        .map(|edge| edge.target.as_str())
        .collect();
    let nodes: Vec<&crate::schema::Node> = candidates
        .iter()
        .filter_map(|index| corpus.nodes.get(*index))
        .filter(|node| is_js_ts(&node.source_file) || node.source_file.is_empty())
        .filter(|node| !methods.contains(node.id.as_str()))
        .collect();
    let same: Vec<&crate::schema::Node> = nodes
        .iter()
        .copied()
        .filter(|node| node.source_file == call.source_file)
        .collect();
    if let [target] = same.as_slice() {
        let method = corpus
            .edges
            .iter()
            .any(|edge| edge.relation == "method" && edge.target == target.id);
        if !method {
            return Some(call_edge(
                call,
                constructor_id(corpus, &target.id).unwrap_or(target.id.as_str()),
                Confidence::Extracted,
            ));
        }
    }
    let direct: Vec<&crate::schema::Node> = nodes
        .iter()
        .copied()
        .filter(|node| {
            node.source_file != call.source_file
                && imports.contains(&(call.source_file.clone(), node.id.clone()))
        })
        .collect();
    let imported: Vec<&crate::schema::Node> = if direct.is_empty() {
        nodes
            .iter()
            .copied()
            .filter(|node| {
                node.source_file != call.source_file
                    && file_imported(corpus, &call.source_file, &node.source_file)
            })
            .collect()
    } else {
        direct
    };
    match imported.as_slice() {
        [target] => Some(call_edge(
            call,
            constructor_id(corpus, &target.id).unwrap_or(target.id.as_str()),
            Confidence::Extracted,
        )),
        [] => None,
        _ => imported
            .iter()
            .copied()
            .find(|node| node.source_file == call.source_file)
            .map(|target| call_edge(call, &target.id, Confidence::Extracted)),
    }
}

fn resolve_indirect(
    call: &RawCall,
    by_name: &HashMap<String, Vec<usize>>,
    imports: &HashSet<(String, String)>,
    corpus: &FileExtraction,
) -> Option<Edge> {
    let methods: HashSet<&str> = corpus
        .edges
        .iter()
        .filter(|edge| edge.relation == "method")
        .map(|edge| edge.target.as_str())
        .collect();
    let candidates: Vec<&crate::schema::Node> = by_name
        .get(&call.callee)?
        .iter()
        .filter_map(|index| corpus.nodes.get(*index))
        .filter(|node| {
            is_js_ts(&node.source_file)
                && node.callable
                && !node.callable_class
                && !methods.contains(node.id.as_str())
        })
        .collect();
    let local: Vec<&crate::schema::Node> = candidates
        .iter()
        .copied()
        .filter(|node| node.source_file == call.source_file)
        .collect();
    let target = if crate::builtins::LANGUAGE_GLOBALS.contains(&call.callee.as_str()) {
        match local.as_slice() {
            [target] => *target,
            _ => return None,
        }
    } else {
        pick_indirect(call, &candidates, imports, corpus)?
    };
    if target.id == call.caller_nid {
        return None;
    }
    Some(Edge {
        source: call.caller_nid.clone(),
        target: target.id.clone(),
        relation: "indirect_call".to_owned(),
        context: call.context.clone(),
        confidence: Confidence::Inferred,
        confidence_score: Some(0.85),
        source_file: call.source_file.clone(),
        source_location: call.source_location.clone(),
        weight: Some(1.0),
        ..Edge::default()
    })
}

fn pick_indirect<'a>(
    call: &RawCall,
    candidates: &[&'a crate::schema::Node],
    imports: &HashSet<(String, String)>,
    corpus: &FileExtraction,
) -> Option<&'a crate::schema::Node> {
    if let [target] = candidates {
        return Some(*target);
    }
    let symbol: Vec<&crate::schema::Node> = candidates
        .iter()
        .copied()
        .filter(|node| imports.contains(&(call.source_file.clone(), node.id.clone())))
        .collect();
    if let [target] = symbol.as_slice() {
        return Some(*target);
    }
    let module: Vec<&crate::schema::Node> = candidates
        .iter()
        .copied()
        .filter(|node| file_imported(corpus, &call.source_file, &node.source_file))
        .collect();
    if let [target] = module.as_slice() {
        return Some(*target);
    }
    crate::resolve::proximity::closest(candidates, &call.source_file)
}

fn constructor_id<'a>(corpus: &'a FileExtraction, class_id: &str) -> Option<&'a str> {
    corpus.edges.iter().find_map(|edge| {
        (edge.relation == "method" && edge.source == class_id)
            .then_some(edge.target.as_str())
            .filter(|target| {
                corpus
                    .nodes
                    .iter()
                    .any(|node| node.id == *target && node.label == ".constructor()")
            })
    })
}

fn file_imported(corpus: &FileExtraction, from: &str, to: &str) -> bool {
    let Some(from_id) = file_id(corpus, from) else {
        return false;
    };
    let Some(to_id) = file_id(corpus, to) else {
        return false;
    };
    corpus.edges.iter().any(|edge| {
        edge.source == from_id
            && edge.target == to_id
            && (edge.relation == "imports_from" || edge.relation == "re_exports")
    })
}

fn file_id<'a>(corpus: &'a FileExtraction, path: &str) -> Option<&'a str> {
    corpus.nodes.iter().find_map(|node| {
        (node.source_file == path && node.label == file_name(path)).then_some(node.id.as_str())
    })
}

fn index_names(corpus: &FileExtraction) -> HashMap<String, Vec<usize>> {
    let mut by_name: HashMap<String, Vec<usize>> = HashMap::new();
    for (index, node) in corpus.nodes.iter().enumerate() {
        if !is_js_ts(&node.source_file) {
            continue;
        }
        let name = node.label.trim_end_matches("()").trim_start_matches('.');
        if name.is_empty() {
            continue;
        }
        by_name.entry(name.to_owned()).or_default().push(index);
    }
    by_name
}

fn import_index(corpus: &FileExtraction) -> HashSet<(String, String)> {
    corpus
        .edges
        .iter()
        .filter(|edge| edge.relation == "imports" || edge.relation == "re_exports")
        .map(|edge| (edge.source_file.clone(), edge.target.clone()))
        .collect()
}

fn call_edge(call: &RawCall, target: &str, confidence: Confidence) -> Edge {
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

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}
