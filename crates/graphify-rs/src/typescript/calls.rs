// Ported from graphify/extractors/engine.py:16680-16820 and graphify/extract.py:16390-16470

use tree_sitter::Node;

use crate::builtins::LANGUAGE_GLOBALS;
use crate::schema::{Confidence, Edge, RawCall};
use crate::syntax::{children, line, named_children, text};
use crate::typescript::Extractor;

pub fn track_module_closures<'t>(root: Node<'t>, file: &mut Extractor<'t>) {
    for statement in crate::syntax::children(root) {
        if statement.kind() != "expression_statement" {
            continue;
        }
        crate::syntax::walk_below(statement, |node| {
            if matches!(
                node.kind(),
                "arrow_function" | "function_expression" | "function" | "generator_function"
            ) {
                if let Some(body) = node.child_by_field_name("body")
                    && !file.bodies.iter().any(|(_, owned)| owned.id() == body.id())
                {
                    file.bodies.push((file.file_id.clone(), body));
                }
                return false;
            }
            true
        });
    }
}

pub fn extract(file: &Extractor) -> (Vec<Edge>, Vec<RawCall>) {
    let mut edges = Vec::new();
    let mut raw_calls = file.pending.clone();
    for (caller, body) in &file.bodies {
        walk(file, *body, caller, &mut edges, &mut raw_calls);
    }
    (edges, raw_calls)
}

fn walk(
    file: &Extractor,
    node: Node,
    caller: &str,
    edges: &mut Vec<Edge>,
    raw_calls: &mut Vec<RawCall>,
) {
    if matches!(
        node.kind(),
        "function_declaration"
            | "generator_function_declaration"
            | "method_definition"
            | "arrow_function"
            | "function_expression"
            | "function"
            | "generator_function"
    ) && node
        .child_by_field_name("body")
        .is_some_and(|body| file.bodies.iter().any(|(_, owned)| owned.id() == body.id()))
    {
        return;
    }
    match node.kind() {
        "call_expression" | "new_expression" => call(file, node, caller, edges, raw_calls),
        "jsx_opening_element" | "jsx_self_closing_element" => {
            jsx(file, node, caller, edges, raw_calls);
        }
        _ => {}
    }
    for child in children(node) {
        walk(file, child, caller, edges, raw_calls);
    }
}

fn call(
    file: &Extractor,
    node: Node,
    caller: &str,
    edges: &mut Vec<Edge>,
    raw_calls: &mut Vec<RawCall>,
) {
    let function = if node.kind() == "new_expression" {
        node.child_by_field_name("constructor")
    } else {
        node.child_by_field_name("function")
    };
    let Some(function) = function else {
        return;
    };
    let line = line(node);
    match function.kind() {
        "identifier" | "type_identifier" => {
            let callee = text(function, file.source);
            if callee == "require" || LANGUAGE_GLOBALS.contains(&callee) {
                return;
            }
            if let Some(target) = file.free.get(callee).or_else(|| file.classes.get(callee)) {
                let target = constructor_of(file, target).unwrap_or(target);
                edges.push(call_edge(
                    caller,
                    target,
                    file.path,
                    line,
                    Confidence::Extracted,
                ));
            } else {
                raw_calls.push(raw(caller, callee, file.path, line, false, None, None));
            }
        }
        "member_expression" => {
            let Some(property) = function.child_by_field_name("property") else {
                return;
            };
            let callee = text(property, file.source);
            let object = function.child_by_field_name("object");
            if object.is_some_and(|object| object.kind() == "this") {
                if let Some(owner) = owner_class(file, caller)
                    && let Some(target) = file.methods.get(&(owner.to_owned(), callee.to_owned()))
                {
                    edges.push(call_edge(
                        caller,
                        target,
                        file.path,
                        line,
                        Confidence::Extracted,
                    ));
                    return;
                }
                raw_calls.push(raw(
                    caller,
                    callee,
                    file.path,
                    line,
                    true,
                    Some("this"),
                    owner_class(file, caller),
                ));
                return;
            }
            if object.is_some_and(|object| object.kind() == "super") {
                raw_calls.push(raw(
                    caller,
                    callee,
                    file.path,
                    line,
                    true,
                    Some("super"),
                    owner_class(file, caller),
                ));
                return;
            }
            let receiver = object
                .filter(|object| object.kind() == "identifier")
                .map(|object| text(object, file.source));
            raw_calls.push(raw(caller, callee, file.path, line, true, receiver, None));
        }
        _ => {}
    }
    if let Some(args) = node.child_by_field_name("arguments") {
        for arg in named_children(args) {
            if arg.kind() != "identifier" {
                continue;
            }
            let name = text(arg, file.source);
            let target = file.nodes.iter().find_map(|node| {
                (node.source_file == file.path
                    && node.label == format!("{name}()")
                    && node.callable)
                    .then(|| node.id.clone())
            });
            if let Some(target) = target {
                edges.push(Edge {
                    source: caller.to_owned(),
                    target: target.clone(),
                    relation: "indirect_call".to_owned(),
                    context: Some("argument".to_owned()),
                    confidence: Confidence::Inferred,
                    confidence_score: Some(0.85),
                    source_file: file.path.to_owned(),
                    source_location: Some(format!("L{}", crate::syntax::line(arg))),
                    weight: Some(1.0),
                    ..Edge::default()
                });
            }
        }
    }
    let _ = named_children;
}

fn jsx(
    file: &Extractor,
    node: Node,
    caller: &str,
    edges: &mut Vec<Edge>,
    raw_calls: &mut Vec<RawCall>,
) {
    let Some(name_node) = node.child_by_field_name("name") else {
        return;
    };
    if name_node.kind() != "identifier" {
        return;
    }
    let callee = text(name_node, file.source);
    if !callee.chars().next().is_some_and(char::is_uppercase) {
        return;
    }
    let line = line(node);
    if let Some(target) = file.free.get(callee).or_else(|| file.classes.get(callee)) {
        edges.push(call_edge(
            caller,
            target,
            file.path,
            line,
            Confidence::Extracted,
        ));
    } else {
        raw_calls.push(raw(caller, callee, file.path, line, false, None, None));
    }
}

fn constructor_of<'a>(file: &'a Extractor, class_id: &str) -> Option<&'a str> {
    file.methods
        .get(&(class_id.to_owned(), "constructor".to_owned()))
        .map(String::as_str)
}

fn owner_class<'a>(file: &'a Extractor, caller: &str) -> Option<&'a str> {
    file.methods
        .iter()
        .find(|(_, id)| id.as_str() == caller)
        .map(|((owner, _), _)| owner.as_str())
}

fn call_edge(source: &str, target: &str, path: &str, line: usize, confidence: Confidence) -> Edge {
    Edge {
        source: source.to_owned(),
        target: target.to_owned(),
        relation: "calls".to_owned(),
        context: Some("call".to_owned()),
        confidence,
        confidence_score: Some(if confidence == Confidence::Inferred {
            0.85
        } else {
            1.0
        }),
        source_file: path.to_owned(),
        source_location: Some(format!("L{line}")),
        weight: Some(1.0),
        ..Edge::default()
    }
}

fn raw(
    caller: &str,
    callee: &str,
    path: &str,
    line: usize,
    member: bool,
    receiver: Option<&str>,
    receiver_type: Option<&str>,
) -> RawCall {
    RawCall {
        caller_nid: caller.to_owned(),
        callee: callee.to_owned(),
        is_member_call: member,
        receiver: receiver.map(str::to_owned),
        receiver_type: receiver_type.map(str::to_owned),
        source_file: path.to_owned(),
        source_location: Some(format!("L{line}")),
        ..RawCall::default()
    }
}
