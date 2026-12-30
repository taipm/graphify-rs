// Ported from graphify/extract.py:6636-6859 and graphify/extract.py:16438-16439

use std::collections::{HashMap, HashSet};

use crate::schema::{Confidence, Edge, FileExtraction};

pub fn resolve(corpus: &mut FileExtraction) {
    crate::resolve::swift_scope::fold_factories(corpus);
    let index = crate::resolve::swift_scope::TypeIndex::new(corpus);
    let mut existing: HashSet<(String, String)> = corpus
        .edges
        .iter()
        .map(|edge| (edge.source.to_string(), edge.target.to_string()))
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
        if crate::builtins::LANGUAGE_GLOBALS.contains(&type_name.as_ref()) {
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
        if (target == raw.caller_nid.as_ref() && receiver != "self")
            || !existing.insert((raw.caller_nid.to_string(), target.clone()))
        {
            continue;
        }
        edges.push(Edge {
            source: raw.caller_nid.clone(),
            target: target.into(),
            relation: relation.into(),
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
                .map(|location| (raw.caller_nid.to_string(), location))
        })
        .collect();
    let files: HashMap<String, String> = corpus
        .nodes
        .iter()
        .map(|node| (node.id.to_string(), node.source_file.to_string()))
        .collect();
    let members: HashSet<String> = corpus
        .nodes
        .iter()
        .filter(|node| node.label.starts_with('.') || node.label.ends_with("()"))
        .map(|node| node.id.to_string())
        .collect();
    for edge in &mut corpus.edges {
        if edge.relation.as_ref() != "calls" || !edge.source_file.ends_with(".swift") {
            continue;
        }
        let Some(location) = edge.source_location.clone() else {
            continue;
        };
        if !explicit.contains(&(edge.source.to_string(), location)) {
            continue;
        }
        let same_file = files
            .get(edge.source.as_ref())
            .zip(files.get(edge.target.as_ref()))
            .is_some_and(|(left, right)| !left.is_empty() && left == right);
        if same_file
            && members.contains(edge.source.as_ref())
            && members.contains(edge.target.as_ref())
        {
            edge.confidence = Confidence::Extracted;
            edge.confidence_score = Some(1.0);
        }
    }
}

fn resolve_bare(corpus: &mut FileExtraction) {
    let nodes_by_id: HashMap<&str, &crate::schema::Node> = corpus
        .nodes
        .iter()
        .map(|node| (node.id.as_ref(), node))
        .collect();
    let methods: HashMap<(String, String), String> = corpus
        .edges
        .iter()
        .filter(|edge| edge.relation.as_ref() == "method")
        .filter_map(|edge| {
            let method = nodes_by_id.get(edge.target.as_ref()).copied()?;
            let owner = nodes_by_id.get(edge.source.as_ref()).copied()?;
            let name = method.label.trim_start_matches('.').trim_end_matches("()");
            Some((
                (owner.label.to_string(), name.to_owned()),
                method.id.to_string(),
            ))
        })
        .collect();
    let functions: HashMap<(String, String), String> = corpus
        .nodes
        .iter()
        .filter(|node| node.label.ends_with("()") && !node.label.starts_with('.'))
        .map(|node| {
            (
                (
                    node.source_file.to_string(),
                    node.label.trim_end_matches("()").to_owned(),
                ),
                node.id.to_string(),
            )
        })
        .collect();
    let mut edges = Vec::new();
    for raw in &corpus.raw_calls {
        if raw.is_member_call || !raw.source_file.ends_with(".swift") {
            continue;
        }
        let target = self_owner(corpus, &raw.caller_nid)
            .and_then(|owner| methods.get(&(owner, raw.callee.to_string())).cloned())
            .or_else(|| {
                functions
                    .get(&(raw.source_file.to_string(), raw.callee.to_string()))
                    .cloned()
            });
        let Some(target) = target else {
            continue;
        };
        if corpus.edges.iter().any(|edge| {
            edge.source == raw.caller_nid
                && edge.target.as_ref() == target
                && edge.relation.as_ref() == "calls"
        }) {
            continue;
        }
        edges.push(Edge {
            source: raw.caller_nid.clone(),
            target: target.into(),
            relation: "calls".into(),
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
                && node.label.as_ref() == node.source_file.rsplit('/').next().unwrap_or("")
        })
        .map(|node| (node.source_file.to_string(), node.id.to_string()))
        .collect();
    let node_file: HashMap<String, String> = corpus
        .nodes
        .iter()
        .map(|node| (node.id.to_string(), node.source_file.to_string()))
        .collect();
    let imports: HashSet<(String, String)> = corpus
        .edges
        .iter()
        .filter(|edge| {
            edge.relation.as_ref() == "imports" || edge.relation.as_ref() == "imports_from"
        })
        .map(|edge| (edge.source.to_string(), edge.target.to_string()))
        .collect();
    let blocked: HashSet<(String, String, String)> = corpus
        .raw_calls
        .iter()
        .filter(|raw| raw.via_stub && !raw.is_member_call && raw.source_file.ends_with(".swift"))
        .filter(|raw| {
            let Some(file) = files.get(raw.source_file.as_ref()) else {
                return true;
            };
            let imported = corpus.nodes.iter().any(|node| {
                node.label == raw.callee
                    && (imports.contains(&(file.clone(), node.id.to_string()))
                        || files
                            .get(node.source_file.as_ref())
                            .is_some_and(|target_file| {
                                imports.contains(&(file.clone(), target_file.clone()))
                            }))
            });
            !imported
        })
        .map(|raw| {
            (
                raw.caller_nid.to_string(),
                raw.callee.to_string(),
                raw.source_location.clone().unwrap_or_default(),
            )
        })
        .collect();
    let labels: HashMap<String, String> = corpus
        .nodes
        .iter()
        .map(|node| (node.id.to_string(), node.label.to_string()))
        .collect();
    corpus.edges.retain(|edge| {
        if edge.relation.as_ref() != "calls" || !edge.source_file.ends_with(".swift") {
            return true;
        }
        let Some(label) = labels.get(edge.target.as_ref()) else {
            return true;
        };
        let location = edge.source_location.clone().unwrap_or_default();
        !blocked.contains(&(edge.source.to_string(), label.clone(), location))
            || node_file
                .get(edge.target.as_ref())
                .is_some_and(|file| file.as_str() == edge.source_file.as_ref())
    });
}

fn drop_owner_constructor_calls(corpus: &mut FileExtraction) {
    let mut owner = HashMap::new();
    for edge in &corpus.edges {
        if edge.relation.as_ref() == "method" {
            owner.insert(edge.target.to_string(), edge.source.to_string());
        }
    }
    corpus.edges.retain(|edge| {
        edge.relation.as_ref() != "calls"
            || owner.get(edge.source.as_ref()) != Some(&edge.target.to_string())
    });
}

fn rewire_unique_types(corpus: &mut FileExtraction) {
    let contained: HashSet<&str> = corpus
        .edges
        .iter()
        .filter(|edge| edge.relation.as_ref() == "contains" || edge.relation.as_ref() == "method")
        .map(|edge| edge.target.as_ref())
        .collect();
    let mut types: HashMap<String, Vec<String>> = HashMap::new();
    for node in &corpus.nodes {
        if node.source_file.ends_with(".swift")
            && contained.contains(node.id.as_ref())
            && !node.label.starts_with('.')
            && !node.label.ends_with("()")
            && !node.label.ends_with(".swift")
        {
            types
                .entry(node.label.to_string())
                .or_default()
                .push(node.id.to_string());
        }
    }
    let stubs: HashMap<String, String> = corpus
        .nodes
        .iter()
        .filter(|node| node.source_file.is_empty())
        .map(|node| (node.id.to_string(), node.label.to_string()))
        .collect();
    for edge in &mut corpus.edges {
        if !matches!(
            edge.relation.as_ref(),
            "references" | "implements" | "inherits"
        ) {
            continue;
        }
        let Some(label) = stubs.get(edge.target.as_ref()) else {
            continue;
        };
        let Some(ids) = types.get(label) else {
            continue;
        };
        if let [target] = ids.as_slice() {
            edge.target = target.as_str().into();
        }
    }
}

fn self_owner(corpus: &FileExtraction, caller: &str) -> Option<String> {
    corpus.edges.iter().find_map(|edge| {
        (edge.relation.as_ref() == "method" && edge.target.as_ref() == caller).then(|| {
            corpus
                .nodes
                .iter()
                .find(|node| node.id == edge.source)
                .map(|node| node.label.to_string())
                .unwrap_or_default()
        })
    })
}

fn collapse_references(corpus: &mut FileExtraction) {
    let mut specific = HashSet::new();
    for edge in &corpus.edges {
        if edge.relation.as_ref() != "references" && edge.source_file.ends_with(".swift") {
            specific.insert((edge.source.to_string(), edge.target.to_string()));
        }
    }
    corpus.edges.retain(|edge| {
        edge.relation.as_ref() != "references"
            || !edge.source_file.ends_with(".swift")
            || !specific.contains(&(edge.source.to_string(), edge.target.to_string()))
    });
}
