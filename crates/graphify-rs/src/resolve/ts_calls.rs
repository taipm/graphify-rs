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
    let mut sites = CallSites::new(&corpus.edges);
    for call in pending {
        crate::resolve::ts_ops::bump(1);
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
            let site = sites.find(&corpus.edges, &extra, &edge, &call.callee, &index);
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
                        source_file: edge.source_file.to_string(),
                        source_location: edge.source_location.clone(),
                    }),
                );
            } else {
                sites.push_extra(extra.len(), &edge);
                extra.push(edge);
            }
        }
    }
    corpus.edges.extend(extra);
    let direct: std::collections::HashMap<(String, String), String> = corpus
        .edges
        .iter()
        .filter(|edge| {
            edge.relation == "calls".into()
                && edge.context.as_deref() == Some("call")
                && is_js_ts(&edge.source_file)
        })
        .map(|edge| {
            (
                (edge.source.to_string(), edge.target.to_string()),
                edge.source_location.clone().unwrap_or_default(),
            )
        })
        .collect();
    corpus.edges.retain(|edge| {
        if edge.relation != "indirect_call".into() {
            return true;
        }
        let key = (edge.source.to_string(), edge.target.to_string());
        let Some(call_at) = direct.get(&key) else {
            return true;
        };
        edge.source_location.as_deref().unwrap_or("") < call_at.as_str()
    });
    for edge in &mut corpus.edges {
        if edge.context.as_deref() == Some("method") {
            edge.context = Some("call".to_owned());
        }
    }
    retarget_type_calls(corpus);
    attribute_underscore_callers(corpus);
}

fn retarget_type_calls(corpus: &mut FileExtraction) {
    let types: HashSet<String> = corpus
        .nodes
        .iter()
        .filter(|node| node.callable_class)
        .map(|node| node.id.to_string())
        .collect();
    let functions: Vec<(String, String, String)> = corpus
        .nodes
        .iter()
        .filter(|node| node.callable && !node.callable_class && !node.label.starts_with('.'))
        .map(|node| {
            (
                node.source_file.to_string(),
                crate::ids::normalize_id(node.label.trim_end_matches("()")),
                node.id.to_string(),
            )
        })
        .collect();
    let type_files: HashMap<String, (String, String)> = corpus
        .nodes
        .iter()
        .filter(|node| node.callable_class)
        .map(|node| {
            (
                node.id.to_string(),
                (
                    node.source_file.to_string(),
                    crate::ids::normalize_id(&node.label),
                ),
            )
        })
        .collect();
    for edge in &mut corpus.edges {
        crate::resolve::ts_ops::bump(1);
        if edge.relation.as_ref() != "calls" || !types.contains(edge.target.as_ref()) {
            continue;
        }
        let Some((file, name)) = type_files.get(edge.target.as_ref()) else {
            continue;
        };
        let type_label = corpus
            .nodes
            .iter()
            .find(|node| node.id == edge.target)
            .map(|node| node.label.to_string())
            .unwrap_or_default();
        let matches: Vec<&String> = functions
            .iter()
            .filter(|(source, label, id)| {
                source == file
                    && label == name
                    && corpus.nodes.iter().any(|node| {
                        node.id.as_ref() == id.as_str()
                            && node.label.trim_end_matches("()") != type_label
                    })
            })
            .map(|(_, _, id)| id)
            .collect();
        if let [id] = matches.as_slice() {
            edge.target = (*id).clone().into();
        }
    }
}

fn attribute_underscore_callers(corpus: &mut FileExtraction) {
    let nodes: HashMap<&str, (&str, &str)> = corpus
        .nodes
        .iter()
        .map(|node| {
            (
                node.id.as_ref(),
                (node.label.as_ref(), node.source_file.as_ref()),
            )
        })
        .collect();
    let mut extra = Vec::new();
    for edge in &corpus.edges {
        if edge.relation != "calls".into()
            || edge.confidence != crate::schema::Confidence::Extracted
        {
            continue;
        }
        let Some((label, source_file)) = nodes.get(edge.source.as_ref()).copied() else {
            continue;
        };
        if !label.starts_with('_') {
            continue;
        }
        let stem = crate::ids::file_stem(source_file);
        let name = label.trim_end_matches("()");
        let plain = crate::ids::make_id(&[&stem, name]);
        if plain.as_str() == edge.source.as_ref() {
            continue;
        }
        if !nodes
            .get(plain.as_str())
            .is_some_and(|(_, file)| *file == source_file)
        {
            continue;
        }
        let target_file = nodes
            .get(edge.target.as_ref())
            .map(|(_, file)| *file)
            .unwrap_or("");
        if target_file == source_file {
            continue;
        }
        let mut copy = edge.clone();
        copy.source = plain.into();
        copy.confidence_score = None;
        extra.push(copy);
    }
    corpus.edges.extend(extra);
}

struct CallSites {
    by_site: HashMap<(String, String), Vec<(bool, usize)>>,
    by_target: HashMap<(String, String), (bool, usize)>,
}

impl CallSites {
    fn new(edges: &[Edge]) -> Self {
        let mut sites = Self {
            by_site: HashMap::new(),
            by_target: HashMap::new(),
        };
        for (index, edge) in edges.iter().enumerate() {
            sites.record(false, index, edge);
        }
        sites
    }

    fn record(&mut self, extra: bool, index: usize, edge: &Edge) {
        if edge.relation != "calls".into() {
            return;
        }
        let location = edge.source_location.clone().unwrap_or_default();
        self.by_site
            .entry((edge.source.to_string(), location))
            .or_default()
            .push((extra, index));
        self.by_target
            .entry((edge.source.to_string(), edge.target.to_string()))
            .or_insert((extra, index));
    }

    fn push_extra(&mut self, index: usize, edge: &Edge) {
        self.record(true, index, edge);
    }

    fn find(
        &self,
        edges: &[Edge],
        extra: &[Edge],
        edge: &Edge,
        callee: &str,
        index: &CallIndex,
    ) -> Option<(bool, usize)> {
        let location = edge.source_location.clone().unwrap_or_default();
        if let Some(slots) = self.by_site.get(&(edge.source.to_string(), location)) {
            for (from_extra, slot) in slots {
                crate::resolve::ts_ops::bump(1);
                let seen = if *from_extra {
                    &extra[*slot]
                } else {
                    &edges[*slot]
                };
                if provisional_site(seen, edge, callee, index) {
                    return Some((*from_extra, *slot));
                }
            }
        }
        self.by_target
            .get(&(edge.source.to_string(), edge.target.to_string()))
            .copied()
    }
}

fn provisional_site(seen: &Edge, edge: &Edge, callee: &str, index: &CallIndex) -> bool {
    if seen.relation != "calls".into()
        || seen.source != edge.source
        || seen.source_location != edge.source_location
        || seen.target == edge.target
    {
        return false;
    }
    seen.target.as_ref() == crate::ids::make_id(&[callee])
        || index.file_nodes.contains(seen.target.as_ref())
}

fn resolve_one(
    call: &RawCall,
    by_name: &HashMap<String, Vec<usize>>,
    imports: &HashSet<(String, String)>,
    locals: &HashMap<(String, String), String>,
    corpus: &FileExtraction,
    index: &CallIndex,
) -> Option<Edge> {
    if let Some(target) = locals.get(&(call.source_file.to_string(), call.callee.to_string())) {
        return Some(call_edge(
            call,
            index.constructor_id(target).unwrap_or(target),
            Confidence::Extracted,
        ));
    }
    let candidates = by_name.get(call.callee.as_ref())?;
    let nodes: Vec<&crate::schema::Node> = candidates
        .iter()
        .filter_map(|slot| corpus.nodes.get(*slot))
        .filter(|node| is_js_ts(&node.source_file) || node.source_file.is_empty())
        .filter(|node| !node.label.starts_with('.'))
        .collect();
    let same: Vec<&crate::schema::Node> = nodes
        .iter()
        .copied()
        .filter(|node| node.source_file == call.source_file)
        .collect();
    if let [target] = same.as_slice() {
        return Some(call_edge(
            call,
            index
                .constructor_id(&target.id)
                .unwrap_or(target.id.as_ref()),
            Confidence::Extracted,
        ));
    }
    let direct: Vec<&crate::schema::Node> = nodes
        .iter()
        .copied()
        .filter(|node| {
            node.source_file != call.source_file
                && imports.contains(&(call.source_file.to_string(), node.id.to_string()))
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
                .unwrap_or(target.id.as_ref()),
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
        .get(call.callee.as_ref())?
        .iter()
        .filter_map(|slot| corpus.nodes.get(*slot))
        .filter(|node| {
            is_js_ts(&node.source_file)
                && node.callable
                && !node.callable_class
                && !node.label.starts_with('.')
        })
        .collect();
    let local: Vec<&crate::schema::Node> = candidates
        .iter()
        .copied()
        .filter(|node| node.source_file == call.source_file)
        .collect();
    let target = if crate::builtins::LANGUAGE_GLOBALS.contains(&call.callee.as_ref()) {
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
        source: call.caller_nid.to_string().into(),
        target: target.id.to_string().into(),
        relation: "indirect_call".to_owned().into(),
        context: call.context.clone(),
        confidence: Confidence::Inferred,
        confidence_score: Some(0.85),
        source_file: call.source_file.to_string().into(),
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
        .filter(|node| imports.contains(&(call.source_file.to_string(), node.id.to_string())))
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
        .filter(|edge| {
            edge.relation.as_ref() == "imports" || edge.relation.as_ref() == "re_exports"
        })
        .map(|edge| (edge.source_file.to_string(), edge.target.to_string()))
        .collect()
}

fn call_edge(call: &RawCall, target: &str, confidence: Confidence) -> Edge {
    Edge {
        source: call.caller_nid.to_string().into(),
        target: target.to_owned().into(),
        relation: "calls".to_owned().into(),
        context: Some(
            call.context
                .clone()
                .filter(|context| context == "method")
                .unwrap_or_else(|| "call".to_owned()),
        ),
        confidence,
        confidence_score: Some(if confidence == Confidence::Inferred {
            0.85
        } else {
            1.0
        }),
        source_file: call.source_file.to_string().into(),
        source_location: call.source_location.clone(),
        weight: Some(1.0),
        ..Edge::default()
    }
}
