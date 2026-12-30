// Ported from graphify/extractors/resolution.py:2368-2433 and graphify/extractors/resolution.py:3380-3463

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use crate::resolve::ts_imports::js_files;
use crate::resolve::ts_parse::{module_of, parse};
use crate::schema::FileExtraction;
use crate::typescript::paths::resolve_specifier;

pub(super) fn export_index(
    root: &Path,
    corpus: &FileExtraction,
    symbols: &HashMap<(String, String), String>,
) -> HashMap<(String, String), String> {
    let mut exports = symbols.clone();
    let mut pending = Vec::new();
    let mut stars = Vec::new();
    for path in js_files(corpus) {
        let Ok(source) = fs::read_to_string(root.join(&path)) else {
            continue;
        };
        let Some(tree) = parse(&path, &source) else {
            continue;
        };
        collect(
            tree.root_node(),
            &source,
            root,
            &path,
            &mut pending,
            &mut stars,
        );
    }
    for _ in 0..12 {
        let mut changed = false;
        for (file, alias, target, original) in &pending {
            if exports.contains_key(&(file.clone(), alias.clone())) {
                continue;
            }
            if let Some(id) = exports.get(&(target.clone(), original.clone())).cloned() {
                exports.insert((file.clone(), alias.clone()), id);
                changed = true;
            }
        }
        for (file, target) in &stars {
            let copied: Vec<(String, String)> = exports
                .iter()
                .filter(|((owner, _), _)| owner == target)
                .map(|((_, name), id)| (name.clone(), id.clone()))
                .collect();
            for (name, id) in copied {
                exports.entry((file.clone(), name)).or_insert_with(|| {
                    changed = true;
                    id
                });
            }
        }
        if !changed {
            break;
        }
    }
    exports
}

fn collect(
    node: tree_sitter::Node,
    source: &str,
    root: &Path,
    path: &str,
    pending: &mut Vec<(String, String, String, String)>,
    stars: &mut Vec<(String, String)>,
) {
    if node.kind() == "export_statement" {
        let target = module_of(node, source).and_then(|raw| resolve_specifier(root, path, &raw));
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            if child.kind() == "export_clause" {
                let mut inner = child.walk();
                for spec in child.children(&mut inner) {
                    if spec.kind() != "export_specifier" {
                        continue;
                    }
                    let Some(name) = spec.child_by_field_name("name") else {
                        continue;
                    };
                    let original = crate::syntax::text(name, source).to_owned();
                    if original == "default" {
                        continue;
                    }
                    let alias = spec
                        .child_by_field_name("alias")
                        .map(|alias| crate::syntax::text(alias, source).to_owned())
                        .unwrap_or_else(|| original.clone());
                    if let Some(target) = &target {
                        pending.push((path.to_owned(), alias, target.clone(), original));
                    } else if let Some(id_name) = Some(original) {
                        pending.push((path.to_owned(), alias, path.to_owned(), id_name));
                    }
                }
            } else if child.kind() == "*"
                && let Some(target) = &target
            {
                stars.push((path.to_owned(), target.clone()));
            }
        }
        return;
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        collect(child, source, root, path, pending, stars);
    }
}
