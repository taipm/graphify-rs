// Ported from graphify/extract.py:6636-6859

use std::collections::HashMap;

use crate::schema::{Confidence, Edge, FileExtraction};

pub fn resolve(corpus: &mut FileExtraction) {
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
    let contained: std::collections::HashSet<&str> = corpus
        .edges
        .iter()
        .filter(|edge| edge.relation == "contains")
        .map(|edge| edge.target.as_str())
        .collect();
    let mut types: HashMap<String, Vec<String>> = HashMap::new();
    for node in &corpus.nodes {
        if node.source_file.ends_with(".swift")
            && contained.contains(node.id.as_str())
            && !node.label.starts_with('.')
            && !node.label.ends_with("()")
        {
            types
                .entry(node.label.clone())
                .or_default()
                .push(node.id.clone());
        }
    }
    let mut edges = Vec::new();
    for raw in &corpus.raw_calls {
        if !raw.is_member_call || !raw.source_file.ends_with(".swift") {
            continue;
        }
        let qualified = raw
            .receiver
            .as_deref()
            .is_some_and(|receiver| receiver.chars().next().is_some_and(char::is_uppercase));
        let owner = if raw.receiver.as_deref() == Some("self") {
            self_owner(corpus, &raw.caller_nid)
        } else if qualified {
            raw.receiver.clone()
        } else {
            raw.receiver_type.clone()
        };
        let Some(owner) = owner else {
            continue;
        };
        if let Some(target) = methods.get(&(owner.clone(), raw.callee.clone())) {
            edges.push(Edge {
                source: raw.caller_nid.clone(),
                target: target.clone(),
                relation: "calls".to_owned(),
                context: Some("call".to_owned()),
                confidence: Confidence::Inferred,
                confidence_score: Some(0.85),
                source_file: raw.source_file.clone(),
                source_location: raw.source_location.clone(),
                weight: Some(1.0),
                ..Edge::default()
            });
            continue;
        }
        if !qualified || crate::builtins::LANGUAGE_GLOBALS.contains(&owner.as_str()) {
            continue;
        }
        let Some(ids) = types.get(&owner) else {
            continue;
        };
        let [type_id] = ids.as_slice() else {
            continue;
        };
        if type_id == &raw.caller_nid {
            continue;
        }
        edges.push(Edge {
            source: raw.caller_nid.clone(),
            target: type_id.clone(),
            relation: "references".to_owned(),
            context: Some("call".to_owned()),
            confidence: Confidence::Extracted,
            confidence_score: Some(1.0),
            source_file: raw.source_file.clone(),
            source_location: raw.source_location.clone(),
            weight: Some(1.0),
            ..Edge::default()
        });
    }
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
        edges.push(Edge {
            source: raw.caller_nid.clone(),
            target,
            relation: "calls".to_owned(),
            context: Some("call".to_owned()),
            confidence: Confidence::Inferred,
            confidence_score: Some(0.85),
            source_file: raw.source_file.clone(),
            source_location: raw.source_location.clone(),
            weight: Some(1.0),
            ..Edge::default()
        });
    }
    corpus.edges.extend(edges);
    let files: std::collections::HashMap<String, String> = corpus
        .nodes
        .iter()
        .map(|node| (node.id.clone(), node.source_file.clone()))
        .collect();
    let members: std::collections::HashSet<String> = corpus
        .nodes
        .iter()
        .filter(|node| node.label.starts_with('.') || node.label.ends_with("()"))
        .map(|node| node.id.clone())
        .collect();
    for edge in &mut corpus.edges {
        if edge.relation != "calls" || !edge.source_file.ends_with(".swift") {
            continue;
        }
        let same_file = files
            .get(&edge.source)
            .zip(files.get(&edge.target))
            .is_some_and(|(left, right)| !left.is_empty() && left == right);
        let target_is_member = members.contains(&edge.target);
        if same_file && members.contains(&edge.source) && target_is_member {
            edge.confidence = crate::schema::Confidence::Extracted;
            edge.confidence_score = Some(1.0);
        }
    }
    rewire_unique_types(corpus);
    drop_owner_constructor_calls(corpus);
    collapse_references(corpus);
}

fn drop_owner_constructor_calls(corpus: &mut FileExtraction) {
    let mut owner = std::collections::HashMap::new();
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
    let contained: std::collections::HashSet<&str> = corpus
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
    let mut specific = std::collections::HashSet::new();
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
