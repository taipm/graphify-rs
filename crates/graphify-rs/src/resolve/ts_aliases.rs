// Ported from graphify/extractors/json_config.py:32-62 and graphify/extractors/json_config.py:291-307

use std::path::Path;

use crate::ids::{file_stem, make_id};
use crate::schema::{Edge, FileExtraction};
use crate::typescript::paths::{paths_base, read_aliases, relative_to_root, resolve_import_path};

pub fn apply(root: &Path, corpus: &mut FileExtraction) {
    rebind_alias_imports(root, corpus);
    path_references(root, corpus);
}

fn rebind_alias_imports(root: &Path, corpus: &mut FileExtraction) {
    let files: std::collections::HashMap<String, String> = corpus
        .nodes
        .iter()
        .filter(|node| {
            !node.source_file.is_empty()
                && node.label == crate::resolve::paths::file_name(&node.source_file)
        })
        .map(|node| (node.source_file.clone(), node.id.clone()))
        .collect();
    for edge in &mut corpus.edges {
        if edge.relation != "imports_from" {
            continue;
        }
        let Some(specifier) = edge.local_alias.as_deref() else {
            continue;
        };
        if specifier.starts_with('.') {
            continue;
        }
        if let Some(target) =
            crate::typescript::paths::resolve_specifier(root, &edge.source_file, specifier)
            && let Some(id) = files.get(&target)
        {
            edge.target.clone_from(id);
        }
    }
}

fn path_references(root: &Path, corpus: &mut FileExtraction) {
    let configs: Vec<String> = corpus
        .nodes
        .iter()
        .filter(|node| {
            let name = crate::resolve::paths::file_name(&node.source_file);
            name == "tsconfig.json" || (name.starts_with("tsconfig.") && name.ends_with(".json"))
        })
        .filter(|node| {
            node.label == crate::resolve::paths::file_name(&node.source_file)
                || node.id == make_id(&[&file_stem(&node.source_file)])
        })
        .map(|node| node.source_file.clone())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    let file_ids: std::collections::HashMap<String, String> = corpus
        .nodes
        .iter()
        .filter(|node| {
            !node.source_file.is_empty()
                && (node.label == crate::resolve::paths::file_name(&node.source_file)
                    || node.id == make_id(&[&file_stem(&node.source_file)]))
        })
        .map(|node| (node.source_file.clone(), node.id.clone()))
        .collect();
    let mut added = Vec::new();
    for config in configs {
        let path = root.join(&config);
        let Some((aliases, _)) = read_aliases(&path) else {
            continue;
        };
        let Some(base) = paths_base(&path) else {
            continue;
        };
        let Some(file_id) = file_ids.get(&config) else {
            continue;
        };
        for (pattern, targets) in aliases {
            if pattern.contains('*') {
                continue;
            }
            for target in targets {
                if target.contains('*') {
                    continue;
                }
                let hit = resolve_import_path(&base.join(&target));
                let Some(relative) = relative_to_root(root, &hit) else {
                    continue;
                };
                let Some(target_id) = file_ids.get(&relative) else {
                    continue;
                };
                added.push(Edge {
                    source: file_id.clone(),
                    target: target_id.clone(),
                    relation: "references".to_owned(),
                    source_file: config.clone(),
                    source_location: Some("L1".to_owned()),
                    weight: Some(1.0),
                    confidence_score: Some(1.0),
                    ..Edge::default()
                });
                break;
            }
        }
    }
    corpus.edges.extend(added);
}
