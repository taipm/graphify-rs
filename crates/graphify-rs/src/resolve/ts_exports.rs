// Ported from graphify/extractors/resolution.py:2368-2433 and graphify/extractors/resolution.py:3380-3463

use std::collections::HashMap;
use std::path::Path;

use rayon::prelude::*;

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
    let mut locals = Vec::new();
    let mut imports: Vec<(String, String, String, String)> = Vec::new();
    let files = js_files(corpus);
    let generation = crate::resolve::ts_parse::generation();
    let collected: Vec<_> = files
        .par_iter()
        .map(|path| {
            crate::resolve::ts_parse::enter(generation);
            collect_file(root, path)
        })
        .collect();
    for (file_pending, file_stars, file_locals, file_imports) in collected {
        pending.extend(file_pending);
        stars.extend(file_stars);
        locals.extend(file_locals);
        imports.extend(file_imports);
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
        let mut by_file: HashMap<String, Vec<(String, String)>> = HashMap::new();
        for ((owner, name), id) in &exports {
            by_file
                .entry(owner.clone())
                .or_default()
                .push((name.clone(), id.clone()));
        }
        for (file, target) in &stars {
            let Some(copied) = by_file.get(target) else {
                continue;
            };
            for (name, id) in copied {
                if let std::collections::hash_map::Entry::Vacant(slot) =
                    exports.entry((file.clone(), name.clone()))
                {
                    slot.insert(id.clone());
                    changed = true;
                }
            }
        }
        for (file, alias, local) in &locals {
            if exports.contains_key(&(file.clone(), alias.clone())) {
                continue;
            }
            let Some((_, _, module, imported)) = imports
                .iter()
                .find(|(owner, local_name, _, _)| owner == file && local_name == local)
            else {
                continue;
            };
            if let Some(id) = exports.get(&(module.clone(), imported.clone())).cloned() {
                exports.insert((file.clone(), alias.clone()), id);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    exports
}

type FileExports = (
    Vec<(String, String, String, String)>,
    Vec<(String, String)>,
    Vec<(String, String, String)>,
    Vec<(String, String, String, String)>,
);

fn collect_file(root: &Path, path: &str) -> FileExports {
    let mut pending = Vec::new();
    let mut stars = Vec::new();
    let mut locals = Vec::new();
    let mut imports = Vec::new();
    let Some(source) = crate::resolve::ts_parse::read_source(root, path) else {
        return (pending, stars, locals, imports);
    };
    let Some(tree) = parse(path, &source) else {
        return (pending, stars, locals, imports);
    };
    collect(
        tree.root_node(),
        &source,
        root,
        path,
        &mut pending,
        &mut stars,
    );
    collect_locals(
        tree.root_node(),
        &source,
        root,
        path,
        &mut locals,
        &mut imports,
    );
    (pending, stars, locals, imports)
}

fn collect_locals(
    node: tree_sitter::Node,
    source: &str,
    root: &Path,
    path: &str,
    locals: &mut Vec<(String, String, String)>,
    imports: &mut Vec<(String, String, String, String)>,
) {
    if node.kind() == "import_statement" {
        if let Some(raw) = module_of(node, source)
            && let Some(module) = resolve_specifier(root, path, &raw)
        {
            for (imported, local) in
                crate::resolve::ts_parse::named_pairs(node, source, "import_specifier")
            {
                imports.push((path.to_owned(), local, module.clone(), imported));
            }
        }
        return;
    }
    if node.kind() == "export_statement" && module_of(node, source).is_none() {
        if let Some(declaration) = node.child_by_field_name("declaration")
            && declaration.kind() == "lexical_declaration"
        {
            let mut cursor = declaration.walk();
            for child in declaration.children(&mut cursor) {
                if child.kind() != "variable_declarator" {
                    continue;
                }
                let Some(name) = child.child_by_field_name("name") else {
                    continue;
                };
                let Some(value) = child.child_by_field_name("value") else {
                    continue;
                };
                if name.kind() == "identifier" && value.kind() == "identifier" {
                    locals.push((
                        path.to_owned(),
                        crate::syntax::text(name, source).to_owned(),
                        crate::syntax::text(value, source).to_owned(),
                    ));
                }
            }
        }
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            if child.kind() != "export_clause" {
                continue;
            }
            let mut inner = child.walk();
            for spec in child.children(&mut inner) {
                if spec.kind() != "export_specifier" {
                    continue;
                }
                let Some(name) = spec.child_by_field_name("name") else {
                    continue;
                };
                let local = crate::syntax::text(name, source).to_owned();
                let alias = spec
                    .child_by_field_name("alias")
                    .map(|alias| crate::syntax::text(alias, source).to_owned())
                    .unwrap_or_else(|| local.clone());
                locals.push((path.to_owned(), alias, local));
            }
        }
        return;
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        collect_locals(child, source, root, path, locals, imports);
    }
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

type ExportCache = HashMap<u64, HashMap<(String, String), String>>;

static EXPORTS: std::sync::LazyLock<std::sync::Mutex<ExportCache>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(HashMap::new()));

fn export_slot() -> std::sync::MutexGuard<'static, ExportCache> {
    match EXPORTS.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

pub(super) fn clear_cached_exports() {
    export_slot().remove(&crate::resolve::ts_parse::generation());
}

pub(super) fn remember_exports(exports: HashMap<(String, String), String>) {
    export_slot().insert(crate::resolve::ts_parse::generation(), exports);
}

pub(super) fn cached_exports() -> Option<HashMap<(String, String), String>> {
    export_slot()
        .get(&crate::resolve::ts_parse::generation())
        .cloned()
}
