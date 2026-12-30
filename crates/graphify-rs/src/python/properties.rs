// Ported from graphify/extractors/engine.py:5267-5330

use std::collections::{HashMap, HashSet};

use tree_sitter::Node;

use crate::python::Extractor;
use crate::python::typing::{local_types, self_attribute_types};
use crate::schema::RawCall;
use crate::syntax::{children, field_text, line, text};
use std::sync::Arc;

pub fn extract(file: &Extractor) -> Vec<RawCall> {
    let mut fields: HashMap<&str, HashSet<&str>> = HashMap::new();
    let mut types: HashMap<String, HashMap<&str, crate::python::typing::LocalType>> =
        HashMap::new();
    for (caller, body) in &file.bodies {
        let method = file.method_owner(caller).is_some();
        if !method && !reads_attribute(*body) {
            continue;
        }
        let function = file.function_node(caller).unwrap_or(*body);
        let locals = local_types(function, file.source);
        if let Some(owner) = file.method_owner(caller) {
            let assigned = fields.entry(owner).or_default();
            for (attribute, _) in self_attribute_types(*body, file.source, &locals) {
                assigned.insert(attribute);
            }
        }
        types.insert((*caller).to_owned(), locals);
    }
    let mut raw_calls = Vec::new();
    for (caller, body) in &file.bodies {
        let owner = file.method_owner(caller).unwrap_or("");
        let assigned = fields.get(owner);
        let locals = types.get(caller);
        walk(*body, caller, owner, assigned, locals, file, &mut raw_calls);
    }
    raw_calls
}

fn walk<'t>(
    node: Node<'t>,
    caller: &str,
    owner: &str,
    assigned: Option<&HashSet<&str>>,
    locals: Option<&HashMap<&'t str, crate::python::typing::LocalType<'t>>>,
    file: &Extractor,
    raw_calls: &mut Vec<RawCall>,
) {
    if matches!(
        node.kind(),
        "function_definition" | "class_definition" | "lambda"
    ) {
        return;
    }
    if node.kind() == "attribute" && !is_call(node) && !is_store(node) {
        record(node, caller, owner, assigned, locals, file, raw_calls);
    }
    let mut cursor = node.walk();
    if cursor.goto_first_child() {
        loop {
            walk(
                cursor.node(),
                caller,
                owner,
                assigned,
                locals,
                file,
                raw_calls,
            );
            if !cursor.goto_next_sibling() {
                break;
            }
        }
    }
}

fn record<'t>(
    node: Node<'t>,
    caller: &str,
    owner: &str,
    assigned: Option<&HashSet<&str>>,
    locals: Option<&HashMap<&'t str, crate::python::typing::LocalType<'t>>>,
    file: &Extractor,
    raw_calls: &mut Vec<RawCall>,
) {
    let Some(object) = node.child_by_field_name("object") else {
        return;
    };
    let Some(attr) = field_text(node, "attribute", file.source) else {
        return;
    };
    let mut receiver = None;
    let mut receiver_type = None;
    if object.kind() == "identifier" {
        let name = text(object, file.source);
        if name == "self" {
            if !owner.is_empty() && assigned.is_none_or(|fields| !fields.contains(attr)) {
                receiver = Some("self".to_owned());
            }
        } else if let Some(class) = locals
            .and_then(|types| types.get(name))
            .and_then(|local| local.class())
        {
            receiver = Some(name.to_owned());
            receiver_type = Some(class.to_owned());
        }
    }
    if receiver.is_none() {
        return;
    }
    raw_calls.push(RawCall {
        caller_nid: Arc::from(caller.to_owned()),
        callee: Arc::from(attr.to_owned()),
        is_member_call: true,
        receiver,
        receiver_type,
        python_attr_read: true,
        source_file: Arc::from(file.path.to_owned()),
        source_location: Some(format!("L{}", line(node))),
        ..RawCall::default()
    });
}

fn reads_attribute(node: Node) -> bool {
    if matches!(
        node.kind(),
        "function_definition" | "class_definition" | "lambda"
    ) {
        return false;
    }
    if node.kind() == "attribute" && !is_call(node) && !is_store(node) {
        let object = node.child_by_field_name("object");
        if object.is_some_and(|object| object.kind() == "identifier") {
            return true;
        }
    }
    children(node).into_iter().any(reads_attribute)
}

fn is_call(node: Node) -> bool {
    node.parent().is_some_and(|parent| {
        parent.kind() == "call" && parent.child_by_field_name("function") == Some(node)
    })
}

fn is_store(node: Node) -> bool {
    let Some(parent) = node.parent() else {
        return false;
    };
    if parent.kind() == "delete_statement" {
        return true;
    }
    matches!(
        parent.kind(),
        "assignment" | "for_statement" | "for_in_clause"
    ) && parent.child_by_field_name("left") == Some(node)
}
