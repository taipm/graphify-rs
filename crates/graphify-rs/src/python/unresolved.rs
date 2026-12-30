// Ported from graphify/extractors/resolution.py:4250-4292 and graphify/extractors/resolution.py:4340-4357

use std::collections::HashMap;
use std::path::Path;

use tree_sitter::Node;

use crate::python::imports;
use crate::python::modules::{resolve_module, under_type_checking};
use crate::syntax::{children, text};

pub fn collect(root: &Path, path: &str, source: &str, tree: Node) -> HashMap<String, String> {
    let current = root.join(path);
    let mut unresolved = HashMap::new();
    let mut bindings = HashMap::new();
    index_bindings(tree, source, &mut bindings);
    visit(tree, root, &current, source, &bindings, &mut unresolved);
    unresolved
}

fn visit(
    node: Node,
    root: &Path,
    current: &Path,
    source: &str,
    bindings: &HashMap<String, usize>,
    unresolved: &mut HashMap<String, String>,
) {
    if node.kind() == "import_from_statement"
        && node
            .parent()
            .is_some_and(|parent| parent.kind() == "module")
    {
        record(node, root, current, source, bindings, unresolved);
    }
    if matches!(
        node.kind(),
        "function_definition" | "class_definition" | "lambda"
    ) {
        return;
    }
    for child in children(node) {
        visit(child, root, current, source, bindings, unresolved);
    }
}

fn record(
    node: Node,
    root: &Path,
    current: &Path,
    source: &str,
    bindings: &HashMap<String, usize>,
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
        if !resolved && stays_bound(node, &local, source, bindings) {
            unresolved.insert(local, raw.to_owned());
        } else {
            unresolved.remove(&local);
        }
    }
}

fn stays_bound(node: Node, name: &str, source: &str, bindings: &HashMap<String, usize>) -> bool {
    if under_type_checking(node, source) {
        return false;
    }
    !bindings
        .get(name)
        .is_some_and(|start| *start > node.start_byte())
}

/// Latest module-scope binding of each name. Function and class bodies are not
/// entered, matching the previous per-import scan.
fn index_bindings(node: Node, source: &str, bindings: &mut HashMap<String, usize>) {
    if !under_type_checking(node, source) {
        record_binding(node, source, bindings);
    }
    if matches!(
        node.kind(),
        "function_definition" | "class_definition" | "lambda"
    ) {
        record_binding(node, source, bindings);
        return;
    }
    for child in children(node) {
        index_bindings(child, source, bindings);
    }
}

fn record_binding(node: Node, source: &str, bindings: &mut HashMap<String, usize>) {
    match node.kind() {
        "function_definition" | "class_definition" => {
            if let Some(name) = crate::syntax::field_text(node, "name", source) {
                note(bindings, name, node.start_byte());
            }
        }
        "import_from_statement" | "import_statement" => {
            for (_, local) in imports::bindings(node, source) {
                note(bindings, &local, node.start_byte());
            }
        }
        "assignment" | "augmented_assignment" => {
            if let Some(left) = node.child_by_field_name("left") {
                note_targets(left, source, node.start_byte(), bindings);
            }
        }
        _ => {}
    }
}

fn note(bindings: &mut HashMap<String, usize>, name: &str, start: usize) {
    bindings
        .entry(name.to_owned())
        .and_modify(|seen| *seen = (*seen).max(start))
        .or_insert(start);
}

fn note_targets(node: Node, source: &str, start: usize, bindings: &mut HashMap<String, usize>) {
    if node.kind() == "identifier" {
        note(bindings, text(node, source), start);
        return;
    }
    for child in children(node) {
        note_targets(child, source, start, bindings);
    }
}
