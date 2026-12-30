// Ported from graphify/extractors/engine.py:7660-7756

use std::collections::HashMap;

use tree_sitter::Node;

use crate::schema::RawCall;
use crate::syntax::{named_children, text};

pub fn annotate(root: Node, source: &str, raw_calls: &mut [RawCall]) {
    let table = type_table(root, source);
    for call in &mut *raw_calls {
        if !call.is_member_call || call.receiver_type.is_some() {
            continue;
        }
        let Some(receiver) = call.receiver.as_deref() else {
            continue;
        };
        if matches!(receiver, "this" | "super") {
            continue;
        }
        if let Some(type_name) = table.get(receiver) {
            call.receiver_type = Some(type_name.clone());
        }
    }
    let fields = field_types(root, source);
    for call in raw_calls {
        if call.receiver_type.is_some() {
            continue;
        }
        let Some(receiver) = call.receiver.as_deref() else {
            continue;
        };
        let Some(field) = receiver.strip_prefix("this.") else {
            continue;
        };
        if let Some(type_name) = fields.get(field) {
            call.receiver_type = Some(type_name.clone());
        }
    }
}

fn type_table(root: Node, source: &str) -> HashMap<String, String> {
    let mut table = HashMap::new();
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        match node.kind() {
            "variable_declarator" => bind_new(node, source, &mut table),
            "required_parameter" | "optional_parameter" => bind_param(node, source, &mut table),
            _ => {}
        }
        stack.extend(crate::syntax::children(node));
    }
    table
}

fn field_types(root: Node, source: &str) -> HashMap<String, String> {
    let mut table = HashMap::new();
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        if matches!(node.kind(), "public_field_definition" | "field_definition")
            && let Some(name) = node.child_by_field_name("name")
            && let Some(annotation) = node.child_by_field_name("type")
            && let Some(type_name) = bare_type(annotation, source)
        {
            table
                .entry(text(name, source).to_owned())
                .or_insert(type_name);
        }
        if node.kind() == "method_definition"
            && node
                .child_by_field_name("name")
                .is_some_and(|name| text(name, source) == "constructor")
            && let Some(params) = node.child_by_field_name("parameters")
        {
            for param in named_children(params) {
                if !named_children(param)
                    .into_iter()
                    .any(|child| matches!(child.kind(), "accessibility_modifier" | "readonly"))
                {
                    continue;
                }
                let Some(pattern) = param.child_by_field_name("pattern") else {
                    continue;
                };
                let Some(annotation) = param.child_by_field_name("type") else {
                    continue;
                };
                if pattern.kind() != "identifier" {
                    continue;
                }
                if let Some(type_name) = bare_type(annotation, source) {
                    table
                        .entry(text(pattern, source).to_owned())
                        .or_insert(type_name);
                }
            }
        }
        stack.extend(crate::syntax::children(node));
    }
    table
}

fn bind_new(node: Node, source: &str, table: &mut HashMap<String, String>) {
    let Some(name) = node.child_by_field_name("name") else {
        return;
    };
    let Some(value) = node.child_by_field_name("value") else {
        return;
    };
    if name.kind() != "identifier" || value.kind() != "new_expression" {
        return;
    }
    let Some(ctor) = value.child_by_field_name("constructor") else {
        return;
    };
    if !matches!(ctor.kind(), "identifier" | "type_identifier") {
        return;
    }
    table
        .entry(text(name, source).to_owned())
        .or_insert_with(|| text(ctor, source).to_owned());
}

fn bind_param(node: Node, source: &str, table: &mut HashMap<String, String>) {
    let Some(pattern) = node.child_by_field_name("pattern") else {
        return;
    };
    let Some(annotation) = node.child_by_field_name("type") else {
        return;
    };
    if pattern.kind() != "identifier" {
        return;
    }
    let Some(type_name) = bare_type(annotation, source) else {
        return;
    };
    table
        .entry(text(pattern, source).to_owned())
        .or_insert(type_name);
}

fn bare_type(annotation: Node, source: &str) -> Option<String> {
    let named: Vec<Node> = named_children(annotation);
    match named.as_slice() {
        [only] if only.kind() == "type_identifier" => Some(text(*only, source).to_owned()),
        _ => union_type(annotation, source),
    }
}

fn union_type(annotation: Node, source: &str) -> Option<String> {
    let inner = named_children(annotation);
    let [union] = inner.as_slice() else {
        return None;
    };
    if union.kind() != "union_type" {
        return None;
    }
    let mut found = None;
    for child in named_children(*union) {
        if child.kind() == "type_identifier" {
            if found.is_some() {
                return None;
            }
            found = Some(text(child, source).to_owned());
        } else if !matches!(text(child, source), "undefined" | "null" | "void")
            && child.kind() != "literal_type"
        {
            return None;
        }
    }
    found
}
