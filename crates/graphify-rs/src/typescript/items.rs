// Ported from graphify/extractors/engine.py:12340-12640 and graphify/extract.py:1633-1679

use tree_sitter::Node;

use crate::ids::DeclKind;
use crate::syntax::{children, field_text, line, text, walk_below};
use crate::typescript::{Extractor, Owner};

pub fn declare_type(extractor: &mut Extractor<'_>, node: Node<'_>) -> Option<Owner> {
    let name = field_text(node, "name", extractor.source)?;
    let id = extractor.declare(name, DeclKind::Type);
    let line = line(node);
    extractor.add_node(&id, name, line, true, true);
    if let Some(declared) = extractor.node_mut(&id) {
        let mut metadata = serde_json::Map::new();
        metadata.insert(
            "type_path".to_owned(),
            serde_json::Value::String(name.to_owned()),
        );
        declared.metadata = Some(metadata);
    }
    let file_id = extractor.file_id.clone();
    extractor.add_edge(&file_id, &id, "contains", line, None);
    extractor.locals.insert(name.to_owned(), id.clone());
    Some(Owner { id })
}

pub fn declare_function(extractor: &mut Extractor<'_>, node: Node<'_>, owner: Option<&Owner>) {
    let Some(name) = field_text(node, "name", extractor.source).or_else(|| {
        children(node)
            .into_iter()
            .find(|child| child.kind() == "property_identifier")
            .map(|child| text(child, extractor.source))
    }) else {
        return;
    };
    let id = match owner {
        Some(owner) => extractor.member(&owner.id, name),
        None => extractor.declare(name, DeclKind::Fn),
    };
    let line = line(node);
    let label = if owner.is_some() {
        format!(".{name}()")
    } else {
        format!("{name}()")
    };
    extractor.add_node(&id, &label, line, true, false);
    if let Some(owner) = owner {
        extractor.add_edge(&owner.id, &id, "method", line, None);
    } else {
        let file_id = extractor.file_id.clone();
        extractor.add_edge(&file_id, &id, "contains", line, None);
        extractor.locals.insert(name.to_owned(), id.clone());
    }
    let _ = node;
}

pub fn declare_function_property(
    extractor: &mut Extractor<'_>,
    node: Node<'_>,
    owner: Option<&Owner>,
) {
    let Some(owner) = owner else {
        return;
    };
    let function_typed = children(node).into_iter().any(|child| {
        child.kind() == "type_annotation"
            && children(child)
                .into_iter()
                .any(|part| part.kind() == "function_type")
    });
    if !function_typed {
        return;
    }
    let Some(name) = children(node)
        .into_iter()
        .find(|child| child.kind() == "property_identifier")
        .map(|child| text(child, extractor.source))
    else {
        return;
    };
    let id = extractor.member(&owner.id, name);
    let line = line(node);
    extractor.add_node(&id, &format!(".{name}()"), line, true, false);
    extractor.add_edge(&owner.id, &id, "method", line, None);
}

pub fn declare_bindings(extractor: &mut Extractor<'_>, node: Node<'_>, owner: Option<&Owner>) {
    if owner.is_some() {
        return;
    }
    for declarator in children(node) {
        if declarator.kind() != "variable_declarator" {
            continue;
        }
        let Some(name) = field_text(declarator, "name", extractor.source) else {
            continue;
        };
        let value = declarator.child_by_field_name("value");
        let callable = value.is_some_and(|value| {
            matches!(
                value.kind(),
                "arrow_function" | "function_expression" | "function"
            )
        });
        let id = extractor.declare(
            name,
            if callable {
                DeclKind::Fn
            } else {
                DeclKind::Var
            },
        );
        let line = line(declarator);
        let label = if callable {
            format!("{name}()")
        } else {
            name.to_owned()
        };
        extractor.add_node(&id, &label, line, callable, false);
        let file_id = extractor.file_id.clone();
        extractor.add_edge(&file_id, &id, "contains", line, None);
        extractor.locals.insert(name.to_owned(), id);
    }
}

pub fn calls(extractor: &mut Extractor<'_>, root: Node<'_>) {
    let mut functions = Vec::new();
    collect_functions(extractor, root, None, &mut functions);
    for (caller, node) in functions {
        record_calls(extractor, node, &caller);
    }
}

fn collect_functions<'t>(
    extractor: &Extractor<'_>,
    node: Node<'t>,
    owner: Option<&str>,
    found: &mut Vec<(String, Node<'t>)>,
) {
    match node.kind() {
        "class_declaration" | "abstract_class_declaration" | "interface_declaration" => {
            let name = field_text(node, "name", extractor.source).unwrap_or_default();
            let id = make_owner(extractor, name);
            if let Some(body) = node.child_by_field_name("body") {
                for child in children(body) {
                    collect_functions(extractor, child, Some(&id), found);
                }
            }
            return;
        }
        "function_declaration" | "generator_function_declaration" | "method_definition" => {
            if let Some(name) = field_text(node, "name", extractor.source).or_else(|| {
                children(node)
                    .into_iter()
                    .find(|child| child.kind() == "property_identifier")
                    .map(|child| text(child, extractor.source))
            }) {
                let id = match owner {
                    Some(owner) => extractor.member(owner, name),
                    None => crate::ids::make_id(&[&extractor.stem, name]),
                };
                found.push((id, node));
            }
            return;
        }
        _ => {}
    }
    for child in children(node) {
        collect_functions(extractor, child, owner, found);
    }
}

fn make_owner(extractor: &Extractor<'_>, name: &str) -> String {
    extractor
        .locals
        .get(name)
        .cloned()
        .unwrap_or_else(|| crate::ids::make_id(&[&extractor.stem, name]))
}

fn record_calls(extractor: &mut Extractor<'_>, node: Node<'_>, caller: &str) {
    let source = extractor.source;
    let locals = local_types(node, source);
    walk_below(node, |child| {
        if child.id() != node.id()
            && matches!(
                child.kind(),
                "function_declaration" | "method_definition" | "arrow_function"
            )
        {
            return false;
        }
        match child.kind() {
            "call_expression" | "new_expression" => {
                if let Some(function) = child
                    .child_by_field_name("function")
                    .or_else(|| child.child_by_field_name("constructor"))
                {
                    record(extractor, function, caller, line(child), &locals, false);
                }
            }
            "jsx_opening_element" | "jsx_self_closing_element" => {
                if let Some(name) = child.child_by_field_name("name") {
                    record(extractor, name, caller, line(child), &locals, true);
                }
            }
            _ => {}
        }
        true
    });
}

fn record(
    extractor: &mut Extractor<'_>,
    function: Node<'_>,
    caller: &str,
    line: usize,
    locals: &std::collections::HashMap<String, String>,
    jsx: bool,
) {
    let source = extractor.source;
    if function.kind() == "member_expression" {
        let method = function
            .child_by_field_name("property")
            .map(|node| text(node, source));
        let receiver = function
            .child_by_field_name("object")
            .map(|node| text(node, source));
        if let Some(method) = method {
            extractor.raw_calls.push(crate::schema::RawCall {
                caller_nid: caller.to_owned(),
                callee: method.to_owned(),
                is_member_call: true,
                receiver: receiver.map(str::to_owned),
                receiver_type: receiver.and_then(|name| locals.get(name).cloned()),
                source_file: extractor.path.to_owned(),
                source_location: Some(format!("L{line}")),
                ..crate::schema::RawCall::default()
            });
        }
        return;
    }
    let name = text(function, source);
    if jsx && !name.chars().next().is_some_and(char::is_uppercase) {
        return;
    }
    if let Some(target) = extractor
        .locals
        .get(name)
        .cloned()
        .or_else(|| extractor.imported.get(name).cloned())
    {
        extractor.edges.push(crate::schema::Edge {
            source: caller.to_owned(),
            target,
            relation: "calls".to_owned(),
            context: Some("call".to_owned()),
            confidence: crate::schema::Confidence::Extracted,
            confidence_score: Some(1.0),
            source_file: extractor.path.to_owned(),
            source_location: Some(format!("L{line}")),
            weight: Some(1.0),
            ..crate::schema::Edge::default()
        });
        return;
    }
    extractor.raw_calls.push(crate::schema::RawCall {
        caller_nid: caller.to_owned(),
        callee: name.to_owned(),
        source_file: extractor.path.to_owned(),
        source_location: Some(format!("L{line}")),
        ..crate::schema::RawCall::default()
    });
}

fn local_types(node: Node<'_>, source: &str) -> std::collections::HashMap<String, String> {
    let mut locals = std::collections::HashMap::new();
    walk_below(node, |child| {
        if child.kind() != "variable_declarator" {
            return true;
        }
        let Some(name) = field_text(child, "name", source) else {
            return true;
        };
        if let Some(value) = child.child_by_field_name("value")
            && value.kind() == "new_expression"
            && let Some(constructor) = value.child_by_field_name("constructor")
        {
            locals.insert(name.to_owned(), text(constructor, source).to_owned());
        }
        true
    });
    locals
}
