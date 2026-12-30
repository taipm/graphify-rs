// Ported from graphify/extract.py:6636-6859 and graphify/extract.py:16438-16439

use std::collections::{HashMap, HashSet};

use crate::schema::{Confidence, Edge, FileExtraction};

pub fn resolve(corpus: &mut FileExtraction) {
    crate::resolve::swift_scope::fold_factories(corpus);
    let index = crate::resolve::swift_scope::TypeIndex::new(corpus);
    let mut existing: HashSet<(String, String)> = corpus
        .edges
        .iter()
        .map(|edge| (edge.source.clone(), edge.target.clone()))
        .collect();
    let mut edges = Vec::new();
    for raw in &corpus.raw_calls {
        if !raw.is_member_call || !raw.source_file.ends_with(".swift") {
            continue;
        }
        let Some(receiver) = raw.receiver.as_deref() else {
            continue;
        };
        let qualified = receiver.chars().next().is_some_and(char::is_uppercase);
        let type_name = if receiver == "self" {
            let Some(owner) = self_owner(corpus, &raw.caller_nid) else {
                continue;
            };
            owner
        } else if qualified {
            receiver.to_owned()
        } else if let Some(found) = corpus
            .swift_types
            .get(&format!("{}\u{1f}{receiver}", raw.source_file))
        {
            found.clone()
        } else {
            continue;
        };
        if crate::builtins::LANGUAGE_GLOBALS.contains(&type_name.as_str()) {
            continue;
        }
        let definitions = index.scoped(&type_name, &raw.caller_nid);
        let [type_id] = definitions.as_slice() else {
            continue;
        };
        let method = index.member(type_id, &raw.callee);
        if receiver == "self" && method.is_none() {
            continue;
        }
        let (target, relation) = match method {
            Some(method) => (method, "calls"),
            None => (type_id.clone(), "references"),
        };
        if (target == raw.caller_nid && receiver != "self")
            || !existing.insert((raw.caller_nid.clone(), target.clone()))
        {
            continue;
        }
        edges.push(Edge {
            source: raw.caller_nid.clone(),
            target,
            relation: relation.to_owned(),
            context: Some("call".to_owned()),
            confidence: if qualified {
                Confidence::Extracted
            } else {
                Confidence::Inferred
            },
            confidence_score: Some(if qualified { 1.0 } else { 0.85 }),
            source_file: raw.source_file.clone(),
            source_location: raw.source_location.clone(),
            weight: Some(1.0),
            ..Edge::default()
        });
    }
    corpus.edges.extend(edges);
    promote_explicit_same_file(corpus);
    resolve_bare(corpus);
    drop_unimported_stubs(corpus);
    rewire_unique_types(corpus);
    drop_owner_constructor_calls(corpus);
    collapse_references(corpus);
}

fn promote_explicit_same_file(corpus: &mut FileExtraction) {
    let explicit: HashSet<(String, String)> = corpus
        .raw_calls
        .iter()
        .filter(|raw| raw.source_file.ends_with(".swift"))
        .filter(|raw| !raw.is_member_call || raw.receiver.as_deref() == Some("self"))
        .filter_map(|raw| {
            raw.source_location
                .clone()
                .map(|location| (raw.caller_nid.clone(), location))
        })
        .collect();
    let files: HashMap<String, String> = corpus
        .nodes
        .iter()
        .map(|node| (node.id.clone(), node.source_file.clone()))
        .collect();
    let members: HashSet<String> = corpus
        .nodes
        .iter()
        .filter(|node| node.label.starts_with('.') || node.label.ends_with("()"))
        .map(|node| node.id.clone())
        .collect();
    for edge in &mut corpus.edges {
        if edge.relation != "calls" || !edge.source_file.ends_with(".swift") {
            continue;
        }
        let Some(location) = edge.source_location.clone() else {
            continue;
        };
        if !explicit.contains(&(edge.source.clone(), location)) {
            continue;
        }
        let same_file = files
            .get(&edge.source)
            .zip(files.get(&edge.target))
            .is_some_and(|(left, right)| !left.is_empty() && left == right);
        if same_file && members.contains(&edge.source) && members.contains(&edge.target) {
            edge.confidence = Confidence::Extracted;
            edge.confidence_score = Some(1.0);
        }
    }
}

fn resolve_bare(corpus: &mut FileExtraction) {
    let methods: HashMap<(String, String), String> = corpus
        .edges
        .iter()
        .filter(|edge| edge.relation == "method")
        .filter_map(|edge| {
            let method = corpus.nodes.iter().find(|node| node.id == edge.target)?;
            let owner = corpus.nodes.iter().find(|node| node.id == edge.source)?;
            let name = method.label.trim_start_matches('.').trim_end_matches("()");
            Some(((owner.label.clone(), name.to_owned()), method.id.clone()))
        })
        .collect();
    let functions: HashMap<(String, String), String> = corpus
        .nodes
        .iter()
        .filter(|node| node.label.ends_with("()") && !node.label.starts_with('.'))
        .map(|node| {
            (
                (
                    node.source_file.clone(),
                    node.label.trim_end_matches("()").to_owned(),
                ),
                node.id.clone(),
            )
        })
        .collect();
    let mut edges = Vec::new();
    for raw in &corpus.raw_calls {
        if raw.is_member_call || !raw.source_file.ends_with(".swift") {
            continue;
        }
        let target = self_owner(corpus, &raw.caller_nid)
            .and_then(|owner| methods.get(&(owner, raw.callee.clone())).cloned())
            .or_else(|| {
                functions
                    .get(&(raw.source_file.clone(), raw.callee.clone()))
                    .cloned()
            });
        let Some(target) = target else {
            continue;
        };
        if corpus.edges.iter().any(|edge| {
            edge.source == raw.caller_nid && edge.target == target && edge.relation == "calls"
        }) {
            continue;
        }
        edges.push(Edge {
            source: raw.caller_nid.clone(),
            target,
            relation: "calls".to_owned(),
            context: Some("call".to_owned()),
            confidence: Confidence::Extracted,
            confidence_score: Some(1.0),
            source_file: raw.source_file.clone(),
            source_location: raw.source_location.clone(),
            weight: Some(1.0),
            ..Edge::default()
        });
    }
    corpus.edges.extend(edges);
}

fn drop_unimported_stubs(corpus: &mut FileExtraction) {
    let files: HashMap<String, String> = corpus
        .nodes
        .iter()
        .filter(|node| {
            !node.source_file.is_empty()
                && node.label == node.source_file.rsplit('/').next().unwrap_or("")
        })
        .map(|node| (node.source_file.clone(), node.id.clone()))
        .collect();
    let node_file: HashMap<String, String> = corpus
        .nodes
        .iter()
        .map(|node| (node.id.clone(), node.source_file.clone()))
        .collect();
    let imports: HashSet<(String, String)> = corpus
        .edges
        .iter()
        .filter(|edge| edge.relation == "imports" || edge.relation == "imports_from")
        .map(|edge| (edge.source.clone(), edge.target.clone()))
        .collect();
    let blocked: HashSet<(String, String, String)> = corpus
        .raw_calls
        .iter()
        .filter(|raw| raw.via_stub && !raw.is_member_call && raw.source_file.ends_with(".swift"))
        .filter(|raw| {
            let Some(file) = files.get(&raw.source_file) else {
                return true;
            };
            let imported = corpus.nodes.iter().any(|node| {
                node.label == raw.callee
                    && (imports.contains(&(file.clone(), node.id.clone()))
                        || files.get(&node.source_file).is_some_and(|target_file| {
                            imports.contains(&(file.clone(), target_file.clone()))
                        }))
            });
            !imported
        })
        .map(|raw| {
            (
                raw.caller_nid.clone(),
                raw.callee.clone(),
                raw.source_location.clone().unwrap_or_default(),
            )
        })
        .collect();
    let labels: HashMap<String, String> = corpus
        .nodes
        .iter()
        .map(|node| (node.id.clone(), node.label.clone()))
        .collect();
    corpus.edges.retain(|edge| {
        if edge.relation != "calls" || !edge.source_file.ends_with(".swift") {
            return true;
        }
        let Some(label) = labels.get(&edge.target) else {
            return true;
        };
        let location = edge.source_location.clone().unwrap_or_default();
        !blocked.contains(&(edge.source.clone(), label.clone(), location))
            || node_file
                .get(&edge.target)
                .is_some_and(|file| file == &edge.source_file)
    });
}

fn drop_owner_constructor_calls(corpus: &mut FileExtraction) {
    let mut owner = HashMap::new();
    for edge in &corpus.edges {
        if edge.relation == "method" {
            owner.insert(edge.target.clone(), edge.source.clone());
        }
    }
    corpus
        .edges
        .retain(|edge| edge.relation != "calls" || owner.get(&edge.source) != Some(&edge.target));
}

fn rewire_unique_types(corpus: &mut FileExtraction) {
    let contained: HashSet<&str> = corpus
        .edges
        .iter()
        .filter(|edge| edge.relation == "contains" || edge.relation == "method")
        .map(|edge| edge.target.as_str())
        .collect();
    let mut types: HashMap<String, Vec<String>> = HashMap::new();
    for node in &corpus.nodes {
        if node.source_file.ends_with(".swift")
            && contained.contains(node.id.as_str())
            && !node.label.starts_with('.')
            && !node.label.ends_with("()")
            && !node.label.ends_with(".swift")
        {
            types
                .entry(node.label.clone())
                .or_default()
                .push(node.id.clone());
        }
    }
    let stubs: HashMap<String, String> = corpus
        .nodes
        .iter()
        .filter(|node| node.source_file.is_empty())
        .map(|node| (node.id.clone(), node.label.clone()))
        .collect();
    for edge in &mut corpus.edges {
        if !matches!(
            edge.relation.as_str(),
            "references" | "implements" | "inherits"
        ) {
            continue;
        }
        let Some(label) = stubs.get(&edge.target) else {
            continue;
        };
        let Some(ids) = types.get(label) else {
            continue;
        };
        if let [target] = ids.as_slice() {
            edge.target.clone_from(target);
        }
    }
}

fn self_owner(corpus: &FileExtraction, caller: &str) -> Option<String> {
    corpus.edges.iter().find_map(|edge| {
        (edge.relation == "method" && edge.target == caller).then(|| {
            corpus
                .nodes
                .iter()
                .find(|node| node.id == edge.source)
                .map(|node| node.label.clone())
                .unwrap_or_default()
        })
    })
}

fn collapse_references(corpus: &mut FileExtraction) {
    let mut specific = HashSet::new();
    for edge in &corpus.edges {
        if edge.relation != "references" && edge.source_file.ends_with(".swift") {
            specific.insert((edge.source.clone(), edge.target.clone()));
        }
    }
    corpus.edges.retain(|edge| {
        edge.relation != "references"
            || !edge.source_file.ends_with(".swift")
            || !specific.contains(&(edge.source.clone(), edge.target.clone()))
    });
}
