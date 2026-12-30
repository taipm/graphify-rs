// Ported from graphify/extractors/engine.py:15989-17400

use std::collections::HashMap;

use tree_sitter::Node;

use crate::builtins::LANGUAGE_GLOBALS;
use crate::schema::RawCall;
use crate::syntax::{children, field_text, line, text};
use crate::typescript::Extractor;

pub fn extract(file: &Extractor) -> Vec<RawCall> {
    let mut raw_calls = Vec::new();
    for (caller, body) in &file.bodies {
        let types = local_types(*body, file.source, &file.aliases);
        walk(*body, caller, file, &types, &mut raw_calls);
    }
    raw_calls
}

fn walk(
    node: Node,
    caller: &str,
    file: &Extractor,
    types: &HashMap<String, String>,
    raw_calls: &mut Vec<RawCall>,
) {
    if nested_callable(node, caller, file) {
        return;
    }
    match node.kind() {
        "call_expression" | "new_expression" => {
            if let Some(call) = call_from(node, caller, file, types) {
                raw_calls.push(call);
            }
        }
        "jsx_opening_element" | "jsx_self_closing_element" => {
            if let Some(call) = jsx_from(node, caller, file) {
                raw_calls.push(call);
            }
        }
        _ => {}
    }
    for child in children(node) {
        walk(child, caller, file, types, raw_calls);
    }
}

fn call_from(
    node: Node,
    caller: &str,
    file: &Extractor,
    types: &HashMap<String, String>,
) -> Option<RawCall> {
    let function = if node.kind() == "new_expression" {
        node.child_by_field_name("constructor")
    } else {
        node.child_by_field_name("function")
    }?;
    let line = line(node);
    match function.kind() {
        "identifier" => {
            let written = text(function, file.source);
            if LANGUAGE_GLOBALS.contains(&written) {
                return None;
            }
            let callee = file
                .aliases
                .get(written)
                .cloned()
                .unwrap_or_else(|| written.to_owned());
            Some(raw(caller, &callee, false, None, None, file.path, line))
        }
        "member_expression" => {
            let property = field_text(function, "property", file.source)?;
            let object = function.child_by_field_name("object")?;
            let receiver = match object.kind() {
                "identifier" | "this" => Some(text(object, file.source).to_owned()),
                "member_expression"
                    if field_text(object, "object", file.source) == Some("this") =>
                {
                    field_text(object, "property", file.source).map(str::to_owned)
                }
                _ => None,
            };
            let this_field = object.kind() == "member_expression"
                && field_text(object, "object", file.source) == Some("this");
            let receiver_type = receiver.as_ref().and_then(|name| {
                if name == "this" || name == "super" {
                    file.method_owner(caller).map(str::to_owned)
                } else if this_field {
                    file.field_type(caller, name)
                } else {
                    types.get(name).cloned()
                }
            });
            let mut call = raw(
                caller,
                property,
                true,
                receiver,
                receiver_type,
                file.path,
                line,
            );
            if this_field {
                call.python_receiver_local = true;
            }
            Some(call)
        }
        _ => None,
    }
}

fn jsx_from(node: Node, caller: &str, file: &Extractor) -> Option<RawCall> {
    let name = node.child_by_field_name("name")?;
    if name.kind() != "identifier" {
        return None;
    }
    let callee = text(name, file.source);
    if callee.chars().next().is_some_and(char::is_lowercase) {
        return None;
    }
    Some(raw(
        caller,
        callee,
        false,
        None,
        None,
        file.path,
        line(node),
    ))
}

fn nested_callable(node: Node, caller: &str, file: &Extractor) -> bool {
    if !matches!(
        node.kind(),
        "function_declaration" | "generator_function_declaration" | "method_definition"
    ) {
        return false;
    }
    let Some(body) = node.child_by_field_name("body") else {
        return false;
    };
    file.bodies
        .iter()
        .any(|(id, tracked)| id != caller && tracked.start_byte() == body.start_byte())
}

fn raw(
    caller: &str,
    callee: &str,
    member: bool,
    receiver: Option<String>,
    receiver_type: Option<String>,
    path: &str,
    line: usize,
) -> RawCall {
    RawCall {
        caller_nid: caller.to_owned(),
        callee: callee.to_owned(),
        is_member_call: member,
        receiver,
        receiver_type,
        source_file: path.to_owned(),
        source_location: Some(format!("L{line}")),
        ..RawCall::default()
    }
}

fn local_types(
    body: Node,
    source: &str,
    aliases: &HashMap<String, String>,
) -> HashMap<String, String> {
    let mut types = HashMap::new();
    collect_types(body, source, aliases, &mut types);
    types
}

fn collect_types(
    node: Node,
    source: &str,
    aliases: &HashMap<String, String>,
    types: &mut HashMap<String, String>,
) {
    if node.kind() == "variable_declarator"
        && let Some(name) = field_text(node, "name", source)
        && node
            .child_by_field_name("name")
            .is_some_and(|item| item.kind() == "identifier")
    {
        if let Some(value) = node.child_by_field_name("value")
            && value.kind() == "new_expression"
            && let Some(ctor) = value.child_by_field_name("constructor")
            && matches!(ctor.kind(), "identifier" | "type_identifier")
        {
            let written = text(ctor, source);
            let ty = aliases
                .get(written)
                .cloned()
                .unwrap_or_else(|| written.to_owned());
            types.entry(name.to_owned()).or_insert(ty);
        }
        if let Some(annotation) = node.child_by_field_name("type")
            && let Some(ty) = bare_type(annotation, source)
        {
            types.entry(name.to_owned()).or_insert(ty);
        }
    }
    if matches!(node.kind(), "required_parameter" | "optional_parameter")
        && let Some(pattern) = node.child_by_field_name("pattern")
        && pattern.kind() == "identifier"
        && let Some(annotation) = node.child_by_field_name("type")
        && let Some(ty) = bare_type(annotation, source)
    {
        types.entry(text(pattern, source).to_owned()).or_insert(ty);
    }
    for child in children(node) {
        collect_types(child, source, aliases, types);
    }
}

fn bare_type(annotation: Node, source: &str) -> Option<String> {
    let mut idents = Vec::new();
    for child in children(annotation) {
        if child.kind() == "type_identifier" {
            idents.push(text(child, source).to_owned());
        } else if child.is_named() && child.kind() != "type_identifier" {
            return None;
        }
    }
    (idents.len() == 1).then(|| idents.remove(0))
}
