// Ported from graphify/extract.py:923-1173

use std::path::Path;

use tree_sitter::Node;

use crate::ids::make_id;
use crate::python::modules::{
    missing_relative_name, relative_to_root, resolve_module, under_type_checking,
};
use crate::schema::{Edge, PythonImport};
use crate::syntax::{field_text, fields, line, text};
use std::sync::Arc;

pub fn extract(
    node: Node,
    source: &str,
    file_id: &str,
    path: &str,
    root: &Path,
    current: &Path,
) -> Vec<Edge> {
    let type_only = under_type_checking(node, source);
    match node.kind() {
        "import_statement" => plain(node, source, file_id, path, root, current, type_only),
        "import_from_statement" => {
            from_import(node, source, file_id, path, root, current, type_only)
        }
        _ => Vec::new(),
    }
}

fn plain(
    node: Node,
    source: &str,
    file_id: &str,
    path: &str,
    root: &Path,
    current: &Path,
    type_only: bool,
) -> Vec<Edge> {
    let mut edges = Vec::new();
    for child in crate::syntax::children(node) {
        if !matches!(child.kind(), "dotted_name" | "aliased_import") {
            continue;
        }
        let raw = text(child, source);
        let (raw_module, raw_alias) = match raw.split_once(" as ") {
            Some((module, alias)) => (module, Some(alias.trim())),
            None => (raw, None),
        };
        let module_name = raw_module.trim().trim_start_matches('.');
        let local = raw_alias.map(str::to_owned).unwrap_or_else(|| {
            module_name
                .split('.')
                .next()
                .unwrap_or(module_name)
                .to_owned()
        });
        let mut target = resolve_module(module_name, current, root, 0);
        if target.as_deref() == Some(current) {
            target = None;
        }
        let target_file = target
            .as_ref()
            .and_then(|path| relative_to_root(path, root));
        let target_id = target_file
            .as_deref()
            .map(|file| make_id(&[&crate::ids::file_stem(file)]))
            .unwrap_or_else(|| make_id(&[module_name]));
        let mut edge = import_edge(file_id, &target_id, "imports", path, line(node), type_only);
        edge.python_import = Some(PythonImport {
            module: module_name.to_owned(),
            bindings: vec![(module_name.to_owned(), local)],
            module_binding: true,
            target_file: target_file.clone(),
        });
        if let Some(alias) = raw_alias {
            edge.local_alias = Some(alias.to_owned());
        }
        edges.push(edge);
    }
    edges
}

fn from_import(
    node: Node,
    source: &str,
    file_id: &str,
    path: &str,
    root: &Path,
    current: &Path,
    type_only: bool,
) -> Vec<Edge> {
    let Some(module_node) = node.child_by_field_name("module_name") else {
        return Vec::new();
    };
    let raw = text(module_node, source);
    let relative = raw.starts_with('.');
    let dots = raw.chars().take_while(|c| *c == '.').count();
    let module_name = raw.trim_start_matches('.');
    let mut target = resolve_module(module_name, current, root, if relative { dots } else { 0 });
    let mut missing = false;
    if relative && target.is_none() {
        let mut base = current.parent().unwrap_or(current).to_path_buf();
        for _ in 0..dots.saturating_sub(1) {
            if let Some(parent) = base.parent() {
                base = parent.to_path_buf();
            }
        }
        let attempted = if module_name.is_empty() {
            base.join("__init__.py")
        } else {
            base.join(format!("{}.py", module_name.replace('.', "/")))
        };
        missing = !attempted.is_file();
        target = Some(attempted);
    }
    if target.as_deref() == Some(current) {
        target = None;
    }
    let target_file = target
        .as_ref()
        .filter(|path| path.is_file())
        .and_then(|path| relative_to_root(path, root));
    let target_id = if missing {
        make_id(&[&missing_relative_name(
            target.as_deref().unwrap_or(current),
            root,
            raw,
        )])
    } else if let Some(file) = &target_file {
        make_id(&[&crate::ids::file_stem(file)])
    } else {
        make_id(&[raw])
    };
    let bindings = bindings(node, source);
    let mut edge = import_edge(
        file_id,
        &target_id,
        "imports_from",
        path,
        line(node),
        type_only,
    );
    edge.python_import = Some(PythonImport {
        module: raw.to_owned(),
        bindings: bindings.clone(),
        module_binding: false,
        target_file: target_file.clone(),
    });
    let mut edges = vec![edge];
    let sub_base = if relative { module_name } else { raw };
    for (imported, local) in &bindings {
        if imported == "*" {
            continue;
        }
        let sub_name = if sub_base.is_empty() {
            imported.clone()
        } else {
            format!("{sub_base}.{imported}")
        };
        let Some(sub_path) =
            resolve_module(&sub_name, current, root, if relative { dots } else { 0 })
        else {
            continue;
        };
        if !sub_path.is_file() || sub_path == current {
            continue;
        }
        if target.as_ref() == Some(&sub_path) {
            continue;
        }
        let Some(sub_file) = relative_to_root(&sub_path, root) else {
            continue;
        };
        let mut sub_edge = import_edge(
            file_id,
            &make_id(&[&crate::ids::file_stem(&sub_file)]),
            "imports_from",
            path,
            line(node),
            type_only,
        );
        if local != imported {
            sub_edge.local_alias = Some(local.clone());
        }
        sub_edge.python_import = Some(PythonImport {
            module: if relative { raw.to_owned() } else { sub_name },
            bindings: vec![(imported.clone(), local.clone())],
            module_binding: false,
            target_file: Some(sub_file),
        });
        edges.push(sub_edge);
    }
    edges
}

pub(crate) fn bindings(node: Node, source: &str) -> Vec<(String, String)> {
    let mut bindings = Vec::new();
    let mut past_import = false;
    for child in crate::syntax::children(node) {
        if child.kind() == "import" {
            past_import = true;
            continue;
        }
        if !past_import {
            continue;
        }
        match child.kind() {
            "dotted_name" => {
                let imported = text(child, source);
                bindings.push((
                    imported.to_owned(),
                    imported.rsplit('.').next().unwrap_or(imported).to_owned(),
                ));
            }
            "aliased_import" => {
                let Some(name) = field_text(child, "name", source) else {
                    continue;
                };
                let local = field_text(child, "alias", source).unwrap_or(name);
                bindings.push((name.to_owned(), local.to_owned()));
            }
            "wildcard_import" => bindings.push(("*".to_owned(), "*".to_owned())),
            _ => {}
        }
    }
    if bindings.is_empty() {
        for item in fields(node, "name") {
            let name = field_text(item, "name", source).unwrap_or(text(item, source));
            let local = field_text(item, "alias", source).unwrap_or(name);
            bindings.push((name.to_owned(), local.to_owned()));
        }
    }
    bindings
}

fn import_edge(
    source: &str,
    target: &str,
    relation: &str,
    path: &str,
    line: usize,
    type_only: bool,
) -> Edge {
    Edge {
        source: Arc::from(source.to_owned()),
        target: Arc::from(target.to_owned()),
        relation: Arc::from(relation.to_owned()),
        context: Some("import".to_owned()),
        source_file: Arc::from(path.to_owned()),
        source_location: Some(format!("L{line}")),
        weight: Some(1.0),
        type_only,
        ..Edge::default()
    }
}
