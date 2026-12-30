// Ported from graphify/extractors/resolution.py:4870-5071

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

use rayon::prelude::*;

use tree_sitter::{Node, Parser};

use crate::grammars::Grammar;
use crate::schema::{Confidence, Edge, FileExtraction};
use crate::syntax::{children, text};

pub fn resolve(root: &Path, corpus: &mut FileExtraction) {
    let files: HashSet<String> = corpus
        .nodes
        .iter()
        .filter(|node| is_python(&node.source_file))
        .map(|node| node.source_file.clone())
        .collect();
    let index = Index::build(corpus);
    let owners = owner_index(corpus);
    let mut paths: Vec<String> = files.into_iter().collect();
    paths.sort();
    let extra: Vec<Edge> = paths
        .par_iter()
        .map_init(
            || {
                let mut parser = Parser::new();
                let ready = parser.set_language(&Grammar::Python.into()).is_ok();
                (parser, ready)
            },
            |(parser, ready), path| {
                if *ready {
                    file_uses(root, path, &index, &owners, parser)
                } else {
                    Vec::new()
                }
            },
        )
        .flatten()
        .collect();
    corpus.edges.extend(extra);
    crate::python::clear_parsed();
}

fn owner_index(corpus: &FileExtraction) -> HashMap<String, HashMap<(String, String), String>> {
    let mut owners: HashMap<String, HashMap<(String, String), String>> = HashMap::new();
    for node in &corpus.nodes {
        if node.source_file.is_empty() {
            continue;
        }
        owners.entry(node.source_file.clone()).or_default().insert(
            (
                node.label
                    .trim_end_matches("()")
                    .trim_start_matches('.')
                    .to_owned(),
                node.source_location.clone().unwrap_or_default(),
            ),
            node.id.clone(),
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
            {
                continue;
            }
            let stem = crate::ids::file_stem(&node.source_file);
            by_stem
                .entry(stem.clone())
                .or_default()
                .insert(node.label.clone(), node.id.clone());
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
    root: &Path,
    path: &str,
    index: &Index,
    owners: &HashMap<String, HashMap<(String, String), String>>,
    parser: &mut Parser,
) -> Vec<Edge> {
    let Ok(source) = fs::read_to_string(root.join(path)) else {
        return Vec::new();
    };
    let padded;
    let source = if source.is_empty() || source.ends_with('\n') {
        source.as_str()
    } else {
        padded = format!("{source}\n");
        padded.as_str()
    };
    let cached = crate::python::take_parsed(path);
    let parsed;
    let (source, tree) = if let Some((cached_source, cached_tree)) = cached.as_ref() {
        (cached_source.as_str(), cached_tree)
    } else {
        let Some(tree) = parser.parse(source, None) else {
            return Vec::new();
        };
        parsed = tree;
        (source, &parsed)
    };
    let targets = import_targets(path, tree.root_node(), source, index);
    if targets.is_empty() {
        return Vec::new();
    }
    let owners = mapped_owners(tree.root_node(), source, path, owners);
    let mut first: HashMap<(String, String), usize> = HashMap::new();
    collect(
        tree.root_node(),
        source,
        &targets,
        &owners,
        &mut first,
        false,
    );
    first
        .into_iter()
        .filter(|((_, target), _)| !target.is_empty())
        .map(|((owner, target), line)| Edge {
            source: owner,
            target,
            relation: "uses".to_owned(),
            confidence: Confidence::Inferred,
            confidence_score: Some(0.95),
            source_file: path.to_owned(),
            source_location: Some(format!("L{line}")),
            weight: Some(0.8),
            ..Edge::default()
        })
        .collect()
}

fn import_targets(path: &str, root: Node, source: &str, index: &Index) -> HashMap<String, String> {
    let mut targets = HashMap::new();
    collect_imports(
        root,
        source,
        path,
        &index.by_stem,
        &index.bare,
        &index.suffix,
        &mut targets,
    );
    targets
}

fn collect_imports(
    node: Node,
    source: &str,
    path: &str,
    by_stem: &HashMap<String, HashMap<String, String>>,
    bare: &HashMap<String, String>,
    suffix: &HashMap<String, Vec<String>>,
    targets: &mut HashMap<String, String>,
) {
    if node.kind() == "import_from_statement"
        && let Some(module) = node.child_by_field_name("module_name")
    {
        let raw = text(module, source);
        if let Some(stem) = resolve_stem(raw, path, by_stem, bare, suffix) {
            for child in children(node) {
                let (imported, local) = match child.kind() {
                    "dotted_name" | "identifier" => {
                        let name = text(child, source);
                        (name, name)
                    }
                    "aliased_import" => {
                        let imported = child
                            .child_by_field_name("name")
                            .map(|name| text(name, source))
                            .unwrap_or("");
                        let local = child
                            .child_by_field_name("alias")
                            .map(|alias| text(alias, source))
                            .unwrap_or(imported);
                        (imported, local)
                    }
                    _ => continue,
                };
                if imported.is_empty() {
                    continue;
                }
                if let Some(id) = by_stem.get(&stem).and_then(|names| names.get(imported)) {
                    targets.insert(local.to_owned(), id.clone());
                }
            }
        }
    }
    for child in children(node) {
        collect_imports(child, source, path, by_stem, bare, suffix, targets);
    }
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
    root: Node,
    source: &str,
    path: &str,
    owners: &HashMap<String, HashMap<(String, String), String>>,
) -> Vec<(usize, usize, String)> {
    let mut mapped = Vec::new();
    let empty = HashMap::new();
    let ids = owners.get(path).unwrap_or(&empty);
    walk_defs(root, source, ids, &mut mapped);
    mapped.sort_by_key(|item| item.0);
    mapped
}

fn walk_defs(
    node: Node,
    source: &str,
    ids: &HashMap<(String, String), String>,
    mapped: &mut Vec<(usize, usize, String)>,
) {
    if matches!(node.kind(), "function_definition" | "class_definition")
        && let Some(name) = node.child_by_field_name("name")
    {
        let line = format!("L{}", name.start_position().row + 1);
        if let Some(id) = ids.get(&(text(name, source).to_owned(), line)) {
            mapped.push((node.start_byte(), node.end_byte(), id.clone()));
        }
    }
    for child in children(node) {
        walk_defs(child, source, ids, mapped);
    }
}

fn collect(
    node: Node,
    source: &str,
    targets: &HashMap<String, String>,
    owners: &[(usize, usize, String)],
    first: &mut HashMap<(String, String), usize>,
    in_import: bool,
) {
    let in_import =
        in_import || matches!(node.kind(), "import_statement" | "import_from_statement");
    if node.kind() == "identifier" && !in_import {
        let name = text(node, source);
        if let Some(target) = targets.get(name)
            && let Some(owner) = owner_of(node.start_byte(), owners)
            && owner != *target
        {
            first
                .entry((owner, target.clone()))
                .or_insert(node.start_position().row + 1);
        }
    }
    for child in children(node) {
        collect(child, source, targets, owners, first, in_import);
    }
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

fn is_python(path: &str) -> bool {
    path.ends_with(".py") || path.ends_with(".pyi")
}
