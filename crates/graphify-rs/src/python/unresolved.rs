// Ported from graphify/extractors/resolution.py:4250-4292 and graphify/extractors/resolution.py:4340-4357

use std::collections::HashMap;
use std::path::Path;

use tree_sitter::Node;

use crate::python::imports;
use crate::python::modules::{resolve_module, under_type_checking};
use crate::syntax::{ancestors, children, text};

pub fn collect(root: &Path, path: &str, source: &str, tree: Node) -> HashMap<String, String> {
    let current = root.join(path);
    let mut unresolved = HashMap::new();
    visit(tree, root, &current, source, &mut unresolved);
    unresolved
}

fn visit(
    node: Node,
    root: &Path,
    current: &Path,
    source: &str,
    unresolved: &mut HashMap<String, String>,
) {
    if node.kind() == "import_from_statement" && module_level(node) {
        record(node, root, current, source, unresolved);
    }
    if matches!(
        node.kind(),
        "function_definition" | "class_definition" | "lambda"
    ) {
        return;
    }
    for child in children(node) {
        visit(child, root, current, source, unresolved);
    }
}

fn record(
    node: Node,
    root: &Path,
    current: &Path,
    source: &str,
    unresolved: &mut HashMap<String, String>,
) {
    let Some(module_node) = node.child_by_field_name("module_name") else {
        return;
    };
    let raw = text(module_node, source);
    if raw.starts_with('.') {
        return;
    }
    let resolved = resolve_module(raw, current, root, 0).is_some();
    for (_, local) in imports::bindings(node, source) {
        if local == "*" {
            continue;
        }
        if !resolved && stays_bound(node, &local, source) {
            unresolved.insert(local, raw.to_owned());
        } else {
            unresolved.remove(&local);
        }
    }
}

fn module_level(node: Node) -> bool {
    ancestors(node).all(|parent| {
        !matches!(
            parent.kind(),
            "function_definition" | "class_definition" | "lambda"
        )
    })
}

fn stays_bound(node: Node, name: &str, source: &str) -> bool {
    if under_type_checking(node, source) {
        return false;
    }
    let Some(root) = root_module(node) else {
        return false;
    };
    !later_binding(root, node.start_byte(), name, source)
}

fn root_module(node: Node) -> Option<Node> {
    let mut current = node;
    while let Some(parent) = current.parent() {
        current = parent;
    }
    (current.kind() == "module").then_some(current)
}

fn later_binding(node: Node, after: usize, name: &str, source: &str) -> bool {
    if node.start_byte() > after && !under_type_checking(node, source) && binds(node, name, source)
    {
        return true;
    }
    if matches!(
        node.kind(),
        "function_definition" | "class_definition" | "lambda"
    ) {
        return node.start_byte() > after && binds(node, name, source);
    }
    children(node)
        .into_iter()
        .any(|child| later_binding(child, after, name, source))
}

fn binds(node: Node, name: &str, source: &str) -> bool {
    match node.kind() {
        "function_definition" | "class_definition" => {
            crate::syntax::field_text(node, "name", source) == Some(name)
        }
        "import_from_statement" | "import_statement" => imports::bindings(node, source)
            .iter()
            .any(|(_, local)| local == name),
        "assignment" | "augmented_assignment" => node
            .child_by_field_name("left")
            .is_some_and(|left| target_has(left, name, source)),
        _ => false,
    }
}

fn target_has(node: Node, name: &str, source: &str) -> bool {
    if node.kind() == "identifier" {
        return text(node, source) == name;
    }
    children(node)
        .into_iter()
        .any(|child| target_has(child, name, source))
}
