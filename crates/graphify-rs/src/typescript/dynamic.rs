// Ported from graphify/extractors/engine.py:6356-6427 and graphify/extract.py:2635-2776

use std::collections::HashSet;
use std::path::Path;

use tree_sitter::Node;

use crate::ids::{file_stem, make_id};
use crate::schema::{Edge, FileType, Node as GraphNode};
use crate::syntax::{line, text};
use crate::typescript::paths::resolve_specifier;

pub fn extract(
    root: &Path,
    path: &str,
    source: &str,
    tree: Node,
    file_id: &str,
    nodes: &mut Vec<GraphNode>,
    edges: &mut Vec<Edge>,
) {
    let mut deferred = HashSet::new();
    walk_imports(tree, source, &mut |node| {
        if type_only(node) {
            return;
        }
        let Some(raw) = specifier(node, source) else {
            return;
        };
        let Some(caller) = enclosing_caller(node, nodes, path, file_id, source) else {
            return;
        };
        let target = deferred_target(root, path, &raw);
        let key = (caller.clone(), target.clone());
        if !deferred.insert(key) {
            return;
        }
        edges.push(Edge {
            source: caller.into(),
            target: target.into(),
            relation: "imports_from".to_owned().into(),
            context: Some("import".to_owned()),
            source_file: path.to_owned().into(),
            source_location: Some(format!("L{}", line(node))),
            weight: Some(1.0),
            ..Edge::default()
        });
    });
    rescue(root, path, source, file_id, nodes, edges);
}

fn rescue(
    root: &Path,
    path: &str,
    source: &str,
    file_id: &str,
    nodes: &mut Vec<GraphNode>,
    edges: &mut Vec<Edge>,
) {
    if path.ends_with(".d.ts") {
        return;
    }
    let mut seen = HashSet::new();
    for (line_no, line_text) in source.lines().enumerate() {
        let trimmed = line_text.trim_start();
        if trimmed.starts_with("//") {
            continue;
        }
        let Some(raw) = rescued_specifier(line_text) else {
            continue;
        };
        if type_only_text(source, line_text, &raw) {
            continue;
        }
        let target = resolved_or_stub(root, path, &raw, nodes);
        if target.is_empty() || !seen.insert(target.clone()) {
            continue;
        }
        let line = format!("L{}", line_no + 1);
        let already = edges.iter().any(|edge| {
            edge.relation == "imports_from".into()
                && edge.source == file_id.into()
                && edge.source_location.as_deref() == Some(line.as_str())
                && (edge.target.as_ref() == target
                    || edge.target == crate::typescript::paths::external_id(&raw).into())
                && edge.context.as_deref() == Some("import")
        });
        if already {
            continue;
        }
        edges.push(Edge {
            source: file_id.to_owned().into(),
            target: target.clone().into(),
            relation: "dynamic_import".to_owned().into(),
            source_file: path.to_owned().into(),
            source_location: Some(format!("L{}", line_no + 1)),
            weight: Some(1.0),
            ..Edge::default()
        });
    }
}

fn walk_imports(node: Node, source: &str, visit: &mut impl FnMut(Node)) {
    if node.kind() == "call_expression" && is_import_call(node, source) {
        visit(node);
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        walk_imports(child, source, visit);
    }
}

fn is_import_call(node: Node, source: &str) -> bool {
    node.child_by_field_name("function")
        .or_else(|| node.child(0))
        .is_some_and(|function| text(function, source) == "import")
}

fn specifier(node: Node, source: &str) -> Option<String> {
    let args = node.child_by_field_name("arguments")?;
    let mut cursor = args.walk();
    for child in args.named_children(&mut cursor) {
        if child.kind() == "string" {
            return Some(text(child, source).trim_matches(['\'', '"']).to_owned());
        }
        if child.kind() == "template_string" {
            let raw = text(child, source);
            if raw.contains("${") {
                return None;
            }
            return Some(raw.trim_matches('`').to_owned());
        }
    }
    None
}

fn type_only(mut node: Node) -> bool {
    while let Some(parent) = node.parent() {
        if matches!(
            parent.kind(),
            "type_annotation"
                | "type_alias_declaration"
                | "type_query"
                | "interface_declaration"
                | "constraint"
        ) {
            return true;
        }
        if matches!(parent.kind(), "statement_block" | "program") {
            return false;
        }
        node = parent;
    }
    false
}

fn enclosing_caller(
    node: Node,
    nodes: &[GraphNode],
    path: &str,
    file_id: &str,
    source: &str,
) -> Option<String> {
    let mut current = node.parent();
    while let Some(parent) = current {
        if matches!(
            parent.kind(),
            "function_declaration"
                | "generator_function_declaration"
                | "method_definition"
                | "arrow_function"
                | "function_expression"
                | "function"
        ) {
            let start = parent.start_position().row + 1;
            if let Some(found) = nodes.iter().find(|item| {
                item.source_file == path.into()
                    && item.source_location.as_deref() == Some(&format!("L{start}"))
                    && (item.callable || !item.label.ends_with(".ts"))
            }) {
                return Some(found.id.to_string());
            }
            if matches!(
                parent.kind(),
                "arrow_function" | "function_expression" | "function"
            ) && module_call_closure(parent)
            {
                return Some(file_id.to_owned());
            }
            if let Some(name) = enclosing_const(parent, source)
                && let Some(found) = nodes
                    .iter()
                    .find(|item| item.source_file.as_ref() == path && item.label.as_ref() == name)
            {
                return Some(found.id.to_string());
            }
        }
        current = parent.parent();
    }
    None
}

fn module_call_closure(function: Node) -> bool {
    let mut current = function.parent();
    while let Some(parent) = current {
        if parent.kind() == "call_expression" {
            return parent.parent().is_some_and(|owner| {
                owner.kind() == "expression_statement"
                    || owner
                        .parent()
                        .is_some_and(|stmt| stmt.kind() == "expression_statement")
            });
        }
        if matches!(parent.kind(), "program" | "statement_block") {
            return false;
        }
        current = parent.parent();
    }
    false
}

fn enclosing_const<'a>(function: Node<'a>, source: &'a str) -> Option<&'a str> {
    let mut current = function.parent();
    while let Some(parent) = current {
        if parent.kind() == "variable_declarator" {
            let name = parent.child_by_field_name("name")?;
            return (name.kind() == "identifier").then(|| text(name, source));
        }
        if matches!(parent.kind(), "program" | "statement_block") {
            return None;
        }
        current = parent.parent();
    }
    None
}

fn deferred_target(root: &Path, path: &str, raw: &str) -> String {
    if let Some(resolved) = resolve_specifier(root, path, raw) {
        return make_id(&[&file_stem(&resolved)]);
    }
    crate::typescript::paths::external_id(raw)
}

fn resolved_or_stub(root: &Path, path: &str, raw: &str, nodes: &mut Vec<GraphNode>) -> String {
    if let Some(resolved) = resolve_specifier(root, path, raw) {
        return make_id(&[&file_stem(&resolved)]);
    }
    stub(path, raw, nodes)
}

fn stub(path: &str, raw: &str, nodes: &mut Vec<GraphNode>) -> String {
    if raw.starts_with('/') {
        return String::new();
    }
    if raw.starts_with('.') {
        let joined = relative_stub(path, raw);
        let id = make_id(&[&file_stem(&joined)]);
        if !nodes.iter().any(|node| node.id.as_ref() == id) {
            nodes.push(GraphNode {
                id: id.clone().into(),
                label: joined
                    .rsplit('/')
                    .next()
                    .unwrap_or(joined.as_str())
                    .to_owned()
                    .into(),
                file_type: FileType::Code,
                node_type: Some("module".to_owned()),
                source_file: joined.into(),
                ..GraphNode::default()
            });
        }
        return id;
    }
    let package = package_name(raw);
    let id = make_id(&[&package]);
    if !nodes.iter().any(|node| node.id.as_ref() == id) {
        nodes.push(GraphNode {
            id: id.clone().into(),
            label: package.clone().into(),
            file_type: FileType::Code,
            node_type: Some("module".to_owned()),
            source_file: package.into(),
            ..GraphNode::default()
        });
    }
    id
}

fn package_name(raw: &str) -> String {
    if raw.starts_with('@') {
        raw.split('/').take(2).collect::<Vec<_>>().join("/")
    } else {
        raw.split('/').next().unwrap_or(raw).to_owned()
    }
}

fn relative_stub(path: &str, raw: &str) -> String {
    let specifier = raw.split(['?', '#']).next().unwrap_or(raw);
    let mut parts: Vec<&str> = path.split('/').collect();
    parts.pop();
    for piece in specifier.split('/') {
        match piece {
            "." | "" => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

fn rescued_specifier(line: &str) -> Option<String> {
    let start = line.find("import(").or_else(|| line.find("import ("))?;
    if start > 0 {
        let prev = line.as_bytes()[start - 1];
        if prev.is_ascii_alphanumeric() || prev == b'_' {
            return None;
        }
    }
    let rest = line[start + "import".len()..].trim_start();
    let rest = rest.strip_prefix('(')?.trim_start();
    let quote = rest.chars().next()?;
    if !matches!(quote, '\'' | '"' | '`') {
        return None;
    }
    let body = &rest[quote.len_utf8()..];
    let end = body.find(quote)?;
    let raw = &body[..end];
    if raw.is_empty() || raw.contains('$') || raw.contains('\n') || make_id(&[raw]).is_empty() {
        return None;
    }
    Some(raw.to_owned())
}

fn type_only_text(_source: &str, line: &str, _raw: &str) -> bool {
    line.contains("import type") || line.contains("typeof import")
}
