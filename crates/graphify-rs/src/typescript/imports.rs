// Ported from graphify/extract.py:1176-1310

use std::path::Path;

use tree_sitter::Node;

use crate::ids::{file_stem, make_id};
use crate::schema::Edge;
use crate::syntax::{children, field_text, line, text};
use crate::typescript::paths::{package_root, resolve_specifier};

pub struct ImportEmit {
    pub edges: Vec<Edge>,
    pub aliases: Vec<(String, String)>,
    pub defaults: Vec<(String, String)>,
}

pub fn extract(node: Node, source: &str, file_id: &str, path: &str, root: &Path) -> ImportEmit {
    let mut emit = ImportEmit {
        edges: Vec::new(),
        aliases: Vec::new(),
        defaults: Vec::new(),
    };
    let is_reexport = node.kind() == "export_statement";
    if is_reexport && !has_from(node, source) {
        return emit;
    }
    let type_only = children(node)
        .into_iter()
        .any(|child| child.kind() == "type" && !child.is_named());
    let Some(raw) = module_specifier(node, source) else {
        return emit;
    };
    let resolved = resolve_specifier(root, path, &raw);
    let target = match &resolved {
        Some(target) => make_id(&[&file_stem(target)]),
        None => make_id(&["ref", package_root(&raw)]),
    };
    if target.is_empty() {
        return emit;
    }
    let mut edge = import_edge(
        file_id,
        &target,
        "imports_from",
        if is_reexport { "re-export" } else { "import" },
        path,
        line(node),
        type_only,
    );
    edge.local_alias = Some(raw.clone());
    emit.edges.push(edge);
    let Some(target_path) = resolved else {
        collect_bindings(node, source, &mut emit, None);
        return emit;
    };
    collect_bindings(node, source, &mut emit, Some(&target_path));
    if is_reexport {
        emit_reexports(
            node,
            source,
            file_id,
            path,
            &target_path,
            type_only,
            &mut emit,
        );
    } else {
        emit_named(
            node,
            source,
            file_id,
            path,
            &target_path,
            type_only,
            &mut emit,
        );
    }
    emit
}

pub fn has_from(node: Node, source: &str) -> bool {
    children(node).into_iter().any(|child| {
        child.kind() == "from" || (child.kind() == "identifier" && text(child, source) == "from")
    }) || module_specifier(node, source).is_some()
}

pub fn default_export_name(root: Node, source: &str) -> Option<String> {
    for child in children(root) {
        if child.kind() != "export_statement" {
            continue;
        }
        if !children(child)
            .into_iter()
            .any(|part| part.kind() == "default")
        {
            continue;
        }
        if let Some(declaration) = child.child_by_field_name("declaration")
            && let Some(name) = field_text(declaration, "name", source)
        {
            return Some(name.to_owned());
        }
        if let Some(value) = child.child_by_field_name("value")
            && value.kind() == "identifier"
        {
            return Some(text(value, source).to_owned());
        }
    }
    None
}

fn module_specifier<'t>(node: Node<'t>, source: &'t str) -> Option<String> {
    for child in children(node) {
        if child.kind() == "string" {
            return Some(unquote(text(child, source)));
        }
        if child.kind() == "import_require_clause" {
            return children(child)
                .into_iter()
                .find(|part| part.kind() == "string")
                .map(|part| unquote(text(part, source)));
        }
    }
    None
}

fn collect_bindings(node: Node, source: &str, emit: &mut ImportEmit, target: Option<&str>) {
    for child in children(node) {
        if child.kind() != "import_clause" {
            continue;
        }
        for sub in children(child) {
            if sub.kind() == "identifier" {
                let local = text(sub, source).to_owned();
                emit.aliases.push((local.clone(), "default".to_owned()));
                if let Some(target) = target {
                    emit.defaults.push((local, target.to_owned()));
                }
            }
        }
    }
}

fn emit_named(
    node: Node,
    source: &str,
    file_id: &str,
    path: &str,
    target_path: &str,
    type_only: bool,
    emit: &mut ImportEmit,
) {
    let stem = file_stem(target_path);
    for child in children(node) {
        if child.kind() != "import_clause" {
            continue;
        }
        for sub in children(child) {
            if sub.kind() != "named_imports" {
                continue;
            }
            for spec in children(sub) {
                if spec.kind() != "import_specifier" {
                    continue;
                }
                let Some(name) = field_text(spec, "name", source) else {
                    continue;
                };
                let local = field_text(spec, "alias", source).unwrap_or(name);
                emit.aliases.push((local.to_owned(), name.to_owned()));
                let mut edge = import_edge(
                    file_id,
                    &make_id(&[&stem, name]),
                    "imports",
                    "import",
                    path,
                    line(node),
                    type_only || children(spec).into_iter().any(|part| part.kind() == "type"),
                );
                edge.local_alias = Some(name.to_owned());
                emit.edges.push(edge);
            }
        }
    }
}

fn emit_reexports(
    node: Node,
    source: &str,
    file_id: &str,
    path: &str,
    target_path: &str,
    type_only: bool,
    emit: &mut ImportEmit,
) {
    let stem = file_stem(target_path);
    for child in children(node) {
        if child.kind() != "export_clause" {
            continue;
        }
        for spec in children(child) {
            if spec.kind() != "export_specifier" {
                continue;
            }
            let Some(name) = field_text(spec, "name", source) else {
                continue;
            };
            if name == "default" {
                continue;
            }
            emit.edges.push(import_edge(
                file_id,
                &make_id(&[&stem, name]),
                "re_exports",
                "re-export",
                path,
                line(node),
                type_only,
            ));
        }
    }
}

fn import_edge(
    source: &str,
    target: &str,
    relation: &str,
    context: &str,
    path: &str,
    line: usize,
    type_only: bool,
) -> Edge {
    Edge {
        source: source.to_owned(),
        target: target.to_owned(),
        relation: relation.to_owned(),
        context: Some(context.to_owned()),
        source_file: path.to_owned(),
        source_location: Some(format!("L{line}")),
        weight: Some(1.0),
        confidence_score: Some(1.0),
        type_only,
        ..Edge::default()
    }
}

fn unquote(raw: &str) -> String {
    raw.trim()
        .trim_matches(|c| c == '\'' || c == '"' || c == '`')
        .to_owned()
}
