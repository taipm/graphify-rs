// Ported from graphify/extract.py:15779-15820 and graphify/extract.py:16425-16468

use std::collections::{HashMap, HashSet};
use std::path::Path;

use crate::resolve::ts_call_index::{CallIndex, local_imports};
use crate::schema::{Confidence, Edge, FileExtraction, RawCall};
use crate::typescript::is_js_ts;

pub fn resolve(root: &Path, corpus: &mut FileExtraction) {
    let pending: Vec<RawCall> = corpus
        .raw_calls
        .iter()
        .filter(|call| is_js_ts(&call.source_file))
        .cloned()
        .collect();
    corpus.raw_calls.retain(|call| !is_js_ts(&call.source_file));
    let by_name = index_names(corpus);
    let imports = import_index(corpus);
    let locals = local_imports(root, corpus);
    let index = CallIndex::new(corpus);
    let mut extra = Vec::new();
    for call in pending {
        if call.is_member_call {
            corpus.raw_calls.push(call);
            continue;
        }
        if call.indirect {
            if let Some(edge) = resolve_indirect(&call, &by_name, &imports, corpus, &index) {
                extra.push(edge);
            }
            continue;
        }
        if let Some(edge) = resolve_one(&call, &by_name, &imports, &locals, corpus, &index) {
            let site = corpus
                .edges
                .iter()
                .position(|seen| provisional_site(seen, &edge, &call.callee, &index))
                .map(|index| (false, index))
                .or_else(|| {
                    extra
                        .iter()
                        .position(|seen| provisional_site(seen, &edge, &call.callee, &index))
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
    retarget_type_calls(corpus);
    attribute_underscore_callers(corpus);
}

fn retarget_type_calls(corpus: &mut FileExtraction) {
    let types: HashSet<String> = corpus
        .nodes
        .iter()
        .filter(|node| node.callable_class)
        .map(|node| node.id.clone())
        .collect();
    let functions: Vec<(String, String, String)> = corpus
        .nodes
        .iter()
        .filter(|node| node.callable && !node.callable_class && !node.label.starts_with('.'))
        .map(|node| {
            (
                node.source_file.clone(),
                crate::ids::normalize_id(node.label.trim_end_matches("()")),
                node.id.clone(),
            )
        })
        .collect();
    let type_files: HashMap<String, (String, String)> = corpus
        .nodes
        .iter()
        .filter(|node| node.callable_class)
        .map(|node| {
            (
                node.id.clone(),
                (
                    node.source_file.clone(),
                    crate::ids::normalize_id(&node.label),
                ),
            )
        })
        .collect();
    for edge in &mut corpus.edges {
        if edge.relation != "calls" || !types.contains(&edge.target) {
            continue;
        }
        let Some((file, name)) = type_files.get(&edge.target) else {
            continue;
        };
        let type_label = corpus
            .nodes
            .iter()
            .find(|node| node.id == edge.target)
            .map(|node| node.label.clone())
            .unwrap_or_default();
        let matches: Vec<&String> = functions
            .iter()
            .filter(|(source, label, id)| {
                source == file
                    && label == name
                    && corpus.nodes.iter().any(|node| {
                        node.id == *id && node.label.trim_end_matches("()") != type_label
                    })
            })
            .map(|(_, _, id)| id)
            .collect();
        if let [id] = matches.as_slice() {
            edge.target = (*id).clone();
        }
    }
}

fn attribute_underscore_callers(corpus: &mut FileExtraction) {
    let nodes: Vec<(String, String, String)> = corpus
        .nodes
        .iter()
        .map(|node| {
            (
                node.id.clone(),
                node.label.clone(),
                node.source_file.clone(),
            )
        })
        .collect();
    let mut extra = Vec::new();
    for edge in &corpus.edges {
        if edge.relation != "calls" || edge.confidence != crate::schema::Confidence::Extracted {
            continue;
        }
        let Some((_, label, source_file)) = nodes.iter().find(|(id, _, _)| id == &edge.source)
        else {
            continue;
        };
        if !label.starts_with('_') {
            continue;
        }
        let stem = crate::ids::file_stem(source_file);
        let name = label.trim_end_matches("()");
        let plain = crate::ids::make_id(&[&stem, name]);
        if plain == edge.source {
            continue;
        }
        if !nodes
            .iter()
            .any(|(id, _, file)| id == &plain && file == source_file)
        {
            continue;
        }
        let target_file = nodes
            .iter()
            .find(|(id, _, _)| id == &edge.target)
            .map(|(_, _, file)| file.as_str())
            .unwrap_or("");
        if target_file == source_file {
            continue;
        }
        let mut copy = edge.clone();
        copy.source = plain;
        copy.confidence_score = None;
        extra.push(copy);
    }
    corpus.edges.extend(extra);
}

fn provisional_site(seen: &Edge, edge: &Edge, callee: &str, index: &CallIndex) -> bool {
    if seen.relation != "calls"
        || seen.source != edge.source
        || seen.source_location != edge.source_location
        || seen.target == edge.target
    {
        return false;
    }
    seen.target == crate::ids::make_id(&[callee]) || index.file_nodes.contains(&seen.target)
}

fn same_call_target(seen: &Edge, edge: &Edge) -> bool {
    seen.relation == "calls" && seen.source == edge.source && seen.target == edge.target
}

fn resolve_one(
    call: &RawCall,
    by_name: &HashMap<String, Vec<usize>>,
    imports: &HashSet<(String, String)>,
    locals: &HashMap<(String, String), String>,
    corpus: &FileExtraction,
    index: &CallIndex,
) -> Option<Edge> {
    if let Some(target) = locals.get(&(call.source_file.clone(), call.callee.clone())) {
        return Some(call_edge(
            call,
            index.constructor_id(target).unwrap_or(target),
            Confidence::Extracted,
        ));
    }
    let candidates = by_name.get(&call.callee)?;
    let nodes: Vec<&crate::schema::Node> = candidates
        .iter()
        .filter_map(|slot| corpus.nodes.get(*slot))
        .filter(|node| is_js_ts(&node.source_file) || node.source_file.is_empty())
        .filter(|node| !index.methods.contains(node.id.as_str()))
        .collect();
    let same: Vec<&crate::schema::Node> = nodes
        .iter()
        .copied()
        .filter(|node| node.source_file == call.source_file)
        .collect();
    if let [target] = same.as_slice()
        && !index.methods.contains(target.id.as_str())
    {
        return Some(call_edge(
            call,
            index
                .constructor_id(&target.id)
                .unwrap_or(target.id.as_str()),
            Confidence::Extracted,
        ));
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
                    && index.file_imported(&call.source_file, &node.source_file)
            })
            .collect()
    } else {
        direct
    };
    match imported.as_slice() {
        [target] => Some(call_edge(
            call,
            index
                .constructor_id(&target.id)
                .unwrap_or(target.id.as_str()),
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
    index: &CallIndex,
) -> Option<Edge> {
    let candidates: Vec<&crate::schema::Node> = by_name
        .get(&call.callee)?
        .iter()
        .filter_map(|slot| corpus.nodes.get(*slot))
        .filter(|node| {
            is_js_ts(&node.source_file)
                && node.callable
                && !node.callable_class
                && !index.methods.contains(node.id.as_str())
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
        pick_indirect(call, &candidates, imports, index)?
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
    index: &CallIndex,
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
        .filter(|node| index.file_imported(&call.source_file, &node.source_file))
        .collect();
    if let [target] = module.as_slice() {
        return Some(*target);
    }
    crate::resolve::proximity::closest(candidates, &call.source_file)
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
