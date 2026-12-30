// Ported from graphify/extractors/resolution.py:4870-5071

use std::collections::HashMap;
use std::path::Path;

use rayon::prelude::*;

use crate::schema::{Confidence, Edge, FileExtraction, PythonUseFacts};

pub fn resolve(_root: &Path, corpus: &mut FileExtraction) {
    let index = Index::build(corpus);
    let owners = owner_index(corpus);
    let mut paths: Vec<String> = corpus.python_uses.keys().cloned().collect();
    paths.sort();
    let extra: Vec<Edge> = paths
        .par_iter()
        .filter_map(|path| corpus.python_uses.get(path).map(|facts| (path, facts)))
        .flat_map(|(path, facts)| file_uses(path, facts, &index, &owners))
        .collect();
    corpus.edges.extend(extra);
    corpus.python_uses.clear();
}

fn owner_index(corpus: &FileExtraction) -> HashMap<String, HashMap<(String, String), String>> {
    let mut owners: HashMap<String, HashMap<(String, String), String>> = HashMap::new();
    for node in &corpus.nodes {
        if node.source_file.is_empty() {
            continue;
        }
        owners
            .entry(node.source_file.to_string())
            .or_default()
            .insert(
                (
                    node.label
                        .trim_end_matches("()")
                        .trim_start_matches('.')
                        .to_owned(),
                    node.source_location.clone().unwrap_or_default(),
                ),
                node.id.to_string(),
            );
    }
    owners
}

struct Index {
    by_stem: HashMap<String, HashMap<String, String>>,
    bare: HashMap<String, String>,
    suffix: HashMap<String, Vec<String>>,
}

impl Index {
    fn build(corpus: &FileExtraction) -> Self {
        let mut by_stem: HashMap<String, HashMap<String, String>> = HashMap::new();
        let mut bare: HashMap<String, String> = HashMap::new();
        for node in &corpus.nodes {
            if node.source_file.is_empty()
                || node.label.ends_with(')')
                || node.label.ends_with(".py")
                || node.label.starts_with('_')
                || node.file_type == crate::schema::FileType::Rationale
                || node.is_package()
            {
                continue;
            }
            let stem = crate::ids::file_stem(node.source_file.as_ref());
            by_stem
                .entry(stem.clone())
                .or_default()
                .insert(node.label.to_string(), node.id.to_string());
            let file_stem = node
                .source_file
                .rsplit('/')
                .next()
                .unwrap_or(&node.source_file)
                .trim_end_matches(".pyi")
                .trim_end_matches(".py");
            bare.entry(file_stem.to_owned()).or_insert(stem);
        }
        let mut suffix: HashMap<String, Vec<String>> = HashMap::new();
        for stem in by_stem.keys() {
            for (index, _) in stem.match_indices('/') {
                suffix
                    .entry(stem[index + 1..].to_owned())
                    .or_default()
                    .push(stem.clone());
            }
        }
        Self {
            by_stem,
            bare,
            suffix,
        }
    }
}

fn file_uses(
    path: &str,
    facts: &PythonUseFacts,
    index: &Index,
    owners: &HashMap<String, HashMap<(String, String), String>>,
) -> Vec<Edge> {
    let targets = import_targets(path, facts, index);
    if targets.is_empty() {
        return Vec::new();
    }
    let owners = mapped_owners(path, facts, owners);
    let mut first: HashMap<(String, String), usize> = HashMap::new();
    for name in &facts.names {
        if let Some(target) = targets.get(&name.name)
            && let Some(owner) = owner_of(name.start, &owners)
            && owner != *target
        {
            first.entry((owner, target.clone())).or_insert(name.line);
        }
    }
    first
        .into_iter()
        .filter(|((_, target), _)| !target.is_empty())
        .map(|((owner, target), line)| Edge {
            source: owner.into(),
            target: target.into(),
            relation: "uses".into(),
            confidence: Confidence::Inferred,
            confidence_score: Some(0.95),
            source_file: path.into(),
            source_location: Some(format!("L{line}")),
            weight: Some(0.8),
            ..Edge::default()
        })
        .collect()
}

fn import_targets(path: &str, facts: &PythonUseFacts, index: &Index) -> HashMap<String, String> {
    let mut targets = HashMap::new();
    for import in &facts.imports {
        let Some(stem) = resolve_stem(
            &import.module,
            path,
            &index.by_stem,
            &index.bare,
            &index.suffix,
        ) else {
            continue;
        };
        if let Some(id) = index
            .by_stem
            .get(&stem)
            .and_then(|names| names.get(&import.imported))
        {
            targets.insert(import.local.clone(), id.clone());
        }
    }
    targets
}

fn resolve_stem(
    raw: &str,
    path: &str,
    by_stem: &HashMap<String, HashMap<String, String>>,
    bare: &HashMap<String, String>,
    suffix: &HashMap<String, Vec<String>>,
) -> Option<String> {
    if raw.starts_with('.') {
        let dots = raw.chars().take_while(|c| *c == '.').count();
        let rest = raw.trim_start_matches('.');
        let mut dir = path.rsplit_once('/').map(|(dir, _)| dir).unwrap_or("");
        for _ in 1..dots {
            dir = dir.rsplit_once('/').map(|(parent, _)| parent).unwrap_or("");
        }
        let stem = if rest.is_empty() {
            if dir.is_empty() {
                "__init__".to_owned()
            } else {
                format!("{dir}/__init__")
            }
        } else if dir.is_empty() {
            rest.replace('.', "/")
        } else {
            format!("{dir}/{}", rest.replace('.', "/"))
        };
        return by_stem.contains_key(&stem).then_some(stem);
    }
    let dotted = raw.replace('.', "/");
    if by_stem.contains_key(&dotted) {
        return Some(dotted);
    }
    if let Some(matches) = suffix.get(&dotted)
        && matches.len() == 1
    {
        return matches.first().cloned();
    }
    let last = raw.rsplit('.').next().unwrap_or(raw);
    bare.get(last)
        .cloned()
        .filter(|stem| by_stem.contains_key(stem))
}

fn mapped_owners(
    path: &str,
    facts: &PythonUseFacts,
    owners: &HashMap<String, HashMap<(String, String), String>>,
) -> Vec<(usize, usize, String)> {
    let empty = HashMap::new();
    let ids = owners.get(path).unwrap_or(&empty);
    let mut mapped: Vec<(usize, usize, String)> = facts
        .defs
        .iter()
        .filter_map(|def| {
            ids.get(&(def.name.clone(), def.line.clone()))
                .map(|id| (def.start, def.end, id.clone()))
        })
        .collect();
    mapped.sort_by_key(|item| item.0);
    mapped
}

fn owner_of(start: usize, owners: &[(usize, usize, String)]) -> Option<String> {
    owners
        .iter()
        .rev()
        .find(|(from, to, _)| start >= *from && start < *to)
        .map(|(_, _, id)| id.clone())
        .and_then(|id| outermost(start, owners, &id))
}

fn outermost(start: usize, owners: &[(usize, usize, String)], inner: &str) -> Option<String> {
    let mut chosen = inner.to_owned();
    for (from, to, id) in owners {
        if start >= *from && start < *to {
            chosen = id.clone();
            break;
        }
    }
    Some(chosen)
}
