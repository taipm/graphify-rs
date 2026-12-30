// Ported from graphify/extract.py:368-532, graphify/extract.py:552-748
// and graphify/extractors/resolution.py:1851-2029 and graphify/extract.py:15653-15664

use std::collections::{HashMap, HashSet};
use std::path::Path;

use crate::ids::{file_stem, make_id};
use crate::python::modules::is_package_dir;
use crate::python::names::STDLIB_MODULES;
use crate::resolve::paths::{file_name, parent};
use crate::schema::{Edge, FileExtraction, Node};

pub fn bind(root: &Path, corpus: &mut FileExtraction) {
    suppress_ambiguous(root, corpus);
    repoint_packages(root, corpus);
    repoint_siblings(root, corpus);
    bind_file_targets(corpus);
    symbol_imports(corpus);
    reexports(corpus);
    uses(corpus);
}

pub fn finish(corpus: &mut FileExtraction) {
    for edge in &mut corpus.edges {
        edge.python_import = None;
        edge.local_alias = None;
    }
}

fn suppress_ambiguous(root: &Path, corpus: &mut FileExtraction) {
    let aliases = module_aliases(root, corpus);
    let ambiguous: HashSet<String> = aliases
        .iter()
        .filter(|(_, files)| files.len() > 1)
        .map(|(id, _)| id.clone())
        .collect();
    if ambiguous.is_empty() {
        for edge in &mut corpus.edges {
            stamp_plain(edge);
        }
        return;
    }
    for edge in &mut corpus.edges {
        stamp_plain(edge);
        let Some(import) = edge.python_import.as_ref() else {
            continue;
        };
        if import.module.contains('.') {
            continue;
        }
        if ambiguous.contains(&make_id(&[&import.module])) {
            edge.target = make_id(&[
                "ambiguous_python_import",
                &edge.source_file,
                edge.source_location.as_deref().unwrap_or(""),
                &import.module,
            ]);
        }
    }
}

fn stamp_plain(edge: &mut Edge) {
    if edge
        .python_import
        .as_ref()
        .is_some_and(|import| import.module_binding)
    {
        // Kept on python_import for member-call resolution.
    }
}

fn module_aliases(root: &Path, corpus: &FileExtraction) -> HashMap<String, HashSet<String>> {
    let mut aliases: HashMap<String, HashSet<String>> = HashMap::new();
    for node in &corpus.nodes {
        if !is_python(&node.source_file) || node.label != file_name(&node.source_file) {
            continue;
        }
        if let Some(module) = module_name(&node.source_file) {
            aliases
                .entry(make_id(&[&module]))
                .or_default()
                .insert(node.source_file.clone());
        }
        let _ = root;
    }
    aliases
}

fn module_name(path: &str) -> Option<String> {
    let stem = file_stem(path);
    let parts: Vec<&str> = stem.split('/').collect();
    if parts.last() == Some(&"__init__") {
        let parent = &parts[..parts.len().saturating_sub(1)];
        (!parent.is_empty()).then(|| parent.join("."))
    } else {
        Some(parts.join("."))
    }
}

fn repoint_packages(root: &Path, corpus: &mut FileExtraction) {
    let node_ids: HashSet<&str> = corpus.nodes.iter().map(|node| node.id.as_str()).collect();
    let mut aliases: HashMap<String, HashSet<String>> = HashMap::new();
    for node in file_nodes(&corpus.nodes) {
        let parts: Vec<&str> = node.source_file.split('/').collect();
        if parts.len() < 2 {
            continue;
        }
        let mut directory = root.join(parent(&node.source_file).unwrap_or(""));
        let mut levels = 0;
        while levels < parts.len() - 1 && is_package_dir(&directory) {
            levels += 1;
            directory = directory.parent().unwrap_or(&directory).to_path_buf();
        }
        if levels == 0 {
            continue;
        }
        let module_parts = &parts[parts.len() - (levels + 1)..];
        if module_parts.len() == parts.len() {
            continue;
        }
        let alias = make_id(&[&file_stem(&module_parts.join("/"))]);
        aliases.entry(alias).or_default().insert(node.id.clone());
        if file_name(&node.source_file).starts_with("__init__") && module_parts.len() > 1 {
            let package = make_id(&[&module_parts[..module_parts.len() - 1].join("/")]);
            aliases.entry(package).or_default().insert(node.id.clone());
        }
    }
    let alias_map: HashMap<String, String> = aliases
        .into_iter()
        .filter(|(alias, files)| files.len() == 1 && !node_ids.contains(alias.as_str()))
        .filter_map(|(alias, files)| files.into_iter().next().map(|file| (alias, file)))
        .collect();
    for edge in &mut corpus.edges {
        if is_python(&edge.source_file)
            && matches!(edge.relation.as_str(), "imports" | "imports_from")
            && let Some(target) = alias_map.get(&edge.target)
        {
            edge.target.clone_from(target);
        }
    }
}

fn repoint_siblings(root: &Path, corpus: &mut FileExtraction) {
    let mut siblings: HashMap<String, HashMap<String, HashSet<String>>> = HashMap::new();
    for node in file_nodes(&corpus.nodes) {
        let directory = parent(&node.source_file).unwrap_or("").to_owned();
        let abs = root.join(&directory);
        if is_package_dir(&abs) {
            continue;
        }
        let stem = file_stem(file_name(&node.source_file));
        if STDLIB_MODULES.contains(&stem.as_str()) {
            continue;
        }
        siblings
            .entry(directory)
            .or_default()
            .entry(make_id(&[&stem]))
            .or_default()
            .insert(node.id.clone());
    }
    for edge in &mut corpus.edges {
        if !is_python(&edge.source_file)
            || !matches!(edge.relation.as_str(), "imports" | "imports_from")
        {
            continue;
        }
        let directory = parent(&edge.source_file).unwrap_or("");
        if let Some(target) = siblings
            .get(directory)
            .and_then(|map| map.get(&edge.target))
            .filter(|files| files.len() == 1)
            .and_then(|files| files.iter().next())
            && target != &edge.source
        {
            edge.target.clone_from(target);
        }
    }
}

fn bind_file_targets(corpus: &mut FileExtraction) {
    let files: HashMap<&str, &str> = file_nodes(&corpus.nodes)
        .map(|node| (node.source_file.as_str(), node.id.as_str()))
        .collect();
    for edge in &mut corpus.edges {
        if let Some(target_file) = edge
            .python_import
            .as_ref()
            .and_then(|import| import.target_file.as_deref())
            && let Some(id) = files.get(target_file)
        {
            edge.target = (*id).to_owned();
        }
    }
}

fn symbol_imports(corpus: &mut FileExtraction) {
    let symbols = top_level_symbols(&corpus.nodes);
    let file_of: HashMap<&str, &str> = file_nodes(&corpus.nodes)
        .map(|node| (node.id.as_str(), node.source_file.as_str()))
        .collect();
    let mut extra = Vec::new();
    for edge in &corpus.edges {
        if edge.relation != "imports_from" {
            continue;
        }
        let Some(import) = &edge.python_import else {
            continue;
        };
        let Some(target_file) = import
            .target_file
            .as_deref()
            .or_else(|| file_of.get(edge.target.as_str()).copied())
        else {
            continue;
        };
        for (imported, local) in &import.bindings {
            if imported == "*" {
                continue;
            }
            if let Some(symbol) = symbols.get(&(target_file, imported.as_str())) {
                extra.push(Edge {
                    source: edge.source.clone(),
                    target: symbol.clone(),
                    relation: "imports".to_owned(),
                    context: Some("import".to_owned()),
                    source_file: edge.source_file.clone(),
                    source_location: edge.source_location.clone(),
                    weight: Some(1.0),
                    type_only: edge.type_only,
                    local_alias: (local != imported).then(|| local.clone()),
                    python_reexport_names: if file_name(&edge.source_file).starts_with("__init__") {
                        vec![local.clone()]
                    } else {
                        Vec::new()
                    },
                    ..Edge::default()
                });
            }
        }
    }
    corpus.edges.extend(extra);
}

fn reexports(corpus: &mut FileExtraction) {
    let mut extra = Vec::new();
    for edge in &corpus.edges {
        let named_relative = edge.python_import.as_ref().is_some_and(|import| {
            import.module.starts_with('.')
                && import.bindings.iter().any(|(imported, _)| imported != "*")
        });
        if edge.relation != "imports_from"
            || !file_name(&edge.source_file).starts_with("__init__")
            || !named_relative
        {
            continue;
        }
        extra.push(Edge {
            source: edge.source.clone(),
            target: edge.target.clone(),
            relation: "re_exports".to_owned(),
            context: Some("export".to_owned()),
            source_file: edge.source_file.clone(),
            source_location: edge.source_location.clone(),
            weight: Some(1.0),
            type_only: edge.type_only,
            ..Edge::default()
        });
    }
    corpus.edges.extend(extra);
}

fn uses(corpus: &mut FileExtraction) {
    let imported: HashMap<(&str, &str), &str> = corpus
        .edges
        .iter()
        .filter(|edge| edge.relation == "imports")
        .map(|edge| {
            (
                (edge.source_file.as_str(), edge.target.as_str()),
                edge.target.as_str(),
            )
        })
        .collect();
    let _ = imported;
    let by_file: HashMap<&str, Vec<&Edge>> = {
        let mut map: HashMap<&str, Vec<&Edge>> = HashMap::new();
        for edge in corpus
            .edges
            .iter()
            .filter(|edge| edge.relation == "imports")
        {
            map.entry(edge.source_file.as_str()).or_default().push(edge);
        }
        map
    };
    let symbols: HashMap<&str, &Node> = corpus
        .nodes
        .iter()
        .map(|node| (node.id.as_str(), node))
        .collect();
    let mut extra = Vec::new();
    for call in corpus.edges.iter().filter(|edge| edge.relation == "calls") {
        let Some(imports) = by_file.get(call.source_file.as_str()) else {
            continue;
        };
        for import in imports {
            if import.target == call.target
                && symbols
                    .get(import.target.as_str())
                    .is_some_and(|node| node.callable_class)
            {
                extra.push(Edge {
                    source: call.source.clone(),
                    target: import.target.clone(),
                    relation: "uses".to_owned(),
                    confidence: crate::schema::Confidence::Inferred,
                    confidence_score: Some(0.95),
                    source_file: call.source_file.clone(),
                    source_location: call.source_location.clone(),
                    weight: Some(0.8),
                    ..Edge::default()
                });
            }
        }
    }
    corpus.edges.extend(extra);
}

fn top_level_symbols(nodes: &[Node]) -> HashMap<(&str, &str), String> {
    let mut symbols = HashMap::new();
    for node in nodes {
        if node.source_file.is_empty() || node.label.starts_with('.') || is_file(node) {
            continue;
        }
        let name = node.label.trim_end_matches("()");
        symbols.insert((node.source_file.as_str(), name), node.id.clone());
    }
    symbols
}

fn file_nodes(nodes: &[Node]) -> impl Iterator<Item = &Node> {
    nodes.iter().filter(|node| is_file(node))
}

fn is_file(node: &Node) -> bool {
    is_python(&node.source_file) && node.label == file_name(&node.source_file)
}

fn is_python(path: &str) -> bool {
    path.ends_with(".py") || path.ends_with(".pyi")
}
