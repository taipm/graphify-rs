// Ported from graphify/extractors/engine.py:14540-14610 and graphify/extractors/engine.py:15680-15840

use tree_sitter::Node;

use crate::schema::{Confidence, RawCall};
use crate::swift::Extractor;
use crate::syntax::{children, line, text, walk_below};

pub fn extract(extractor: &mut Extractor<'_>) {
    let bodies = std::mem::take(&mut extractor.bodies);
    for body in &bodies {
        crate::swift::types::record_locals(extractor, body.node);
        call_sites(extractor, body.node, &body.caller);
    }
    extractor.bodies = bodies;
    let initializers = std::mem::take(&mut extractor.initializers);
    for (owner, node) in &initializers {
        call_sites(extractor, *node, owner);
    }
    extractor.initializers = initializers;
}

pub(super) fn type_refs(
    extractor: &mut Extractor<'_>,
    node: Node<'_>,
    caller: &str,
    owner: Option<&str>,
) {
    let skip = generic_names(node, extractor.source);
    for child in children(node) {
        if child.kind() != "parameter" {
            continue;
        }
        let type_node = child.child_by_field_name("type").unwrap_or(child);
        for (name, generic) in collect_refs(type_node, extractor.source) {
            if skip.contains(&name) {
                continue;
            }
            reference(
                extractor,
                caller,
                name,
                line(child),
                if generic {
                    "generic_arg"
                } else {
                    "parameter_type"
                },
                false,
                owner,
            );
        }
    }
    if let Some(returned) = return_type(node) {
        let refs = collect_refs(returned, extractor.source);
        let plain = returned.kind() == "user_type"
            && refs.iter().filter(|(_, generic)| !generic).count() == 1;
        for (name, generic) in refs {
            if skip.contains(&name) {
                continue;
            }
            reference(
                extractor,
                caller,
                name,
                line(node),
                if generic {
                    "generic_arg"
                } else {
                    "return_type"
                },
                plain && !generic,
                owner,
            );
        }
    }
}

pub fn field_refs_from<'t>(node: Node<'t>, source: &'t str) -> Vec<(&'t str, bool)> {
    collect_refs(node, source)
}

pub fn field_refs<'t>(node: Node<'t>, source: &'t str) -> Vec<(&'t str, bool)> {
    let Some(annotation) = children(node)
        .into_iter()
        .find(|child| child.kind() == "type_annotation")
    else {
        return Vec::new();
    };
    collect_refs(annotation, source)
}

fn collect_refs<'t>(node: Node<'t>, source: &'t str) -> Vec<(&'t str, bool)> {
    let mut refs = Vec::new();
    collect_refs_into(node, source, false, &mut refs);
    refs
}

fn collect_refs_into<'t>(
    node: Node<'t>,
    source: &'t str,
    generic: bool,
    refs: &mut Vec<(&'t str, bool)>,
) {
    match node.kind() {
        "user_type" => {
            if let Some(name) = children(node)
                .into_iter()
                .find(|child| child.kind() == "type_identifier")
                .map(|child| text(child, source))
                && name != "Self"
            {
                refs.push((name, generic));
            }
            for child in children(node) {
                if child.kind() == "type_arguments" {
                    for arg in children(child) {
                        collect_refs_into(arg, source, true, refs);
                    }
                }
            }
        }
        "type_identifier" => {
            let name = text(node, source);
            if name != "Self" {
                refs.push((name, generic));
            }
        }
        _ => {
            for child in children(node) {
                collect_refs_into(child, source, generic, refs);
            }
        }
    }
}

fn generic_names<'t>(node: Node<'t>, source: &'t str) -> Vec<&'t str> {
    let mut names = Vec::new();
    let mut scope = Some(node);
    while let Some(current) = scope {
        for child in children(current) {
            if child.kind() != "type_parameters" {
                continue;
            }
            for param in children(child) {
                if param.kind() != "type_parameter" {
                    continue;
                }
                if let Some(name) = children(param)
                    .into_iter()
                    .find(|part| part.kind() == "type_identifier")
                    .map(|part| text(part, source))
                {
                    names.push(name);
                }
            }
        }
        scope = current.parent();
    }
    names
}

fn call_sites(extractor: &mut Extractor<'_>, node: Node<'_>, caller: &str) {
    let source = extractor.source;
    let locals = local_types(node, source);
    walk_below(node, |child| {
        if matches!(
            child.kind(),
            "function_declaration" | "class_declaration" | "protocol_declaration"
        ) && child.id() != node.id()
        {
            return false;
        }
        if child.kind() == "call_expression" {
            record_call(extractor, child, caller, source, &locals);
        }
        true
    });
}

fn receiver_name(node: Node<'_>, source: &str) -> Option<String> {
    if node.kind() == "simple_identifier" {
        return Some(text(node, source).to_owned());
    }
    if node.kind() == "self_expression" {
        return Some("self".to_owned());
    }
    if node.kind() != "navigation_expression" {
        return None;
    }
    let head = children(node).into_iter().next()?;
    if head.kind() == "simple_identifier" {
        return Some(text(head, source).to_owned());
    }
    if head.kind() == "self_expression" {
        return children(node).into_iter().find_map(|child| {
            (child.kind() == "navigation_suffix").then(|| {
                children(child)
                    .into_iter()
                    .find(|part| part.kind() == "simple_identifier")
                    .map(|part| text(part, source).to_owned())
            })?
        });
    }
    None
}

fn local_types(node: Node<'_>, source: &str) -> std::collections::HashMap<String, String> {
    let mut locals = std::collections::HashMap::new();
    walk_below(node, |child| {
        if child.kind() != "property_declaration" {
            return true;
        }
        let name = children(child).into_iter().find_map(|part| {
            (part.kind() == "pattern")
                .then(|| {
                    children(part)
                        .into_iter()
                        .find(|item| item.kind() == "simple_identifier")
                        .map(|item| text(item, source).to_owned())
                })
                .flatten()
        });
        let constructed = children(child).into_iter().find_map(|part| {
            (part.kind() == "call_expression")
                .then(|| children(part).into_iter().next())
                .flatten()
                .and_then(|callee| {
                    (callee.kind() == "simple_identifier").then(|| text(callee, source).to_owned())
                })
        });
        if let (Some(name), Some(constructed)) = (name, constructed) {
            locals.insert(name, constructed);
        }
        true
    });
    locals
}

fn record_call(
    extractor: &mut Extractor<'_>,
    node: Node<'_>,
    caller: &str,
    source: &str,
    locals: &std::collections::HashMap<String, String>,
) {
    let Some(target) = children(node).into_iter().next() else {
        return;
    };
    let line = line(node);
    if target.kind() == "navigation_expression" {
        let method = children(target)
            .into_iter()
            .rev()
            .find(|child| child.kind() == "navigation_suffix")
            .and_then(|suffix| {
                children(suffix)
                    .into_iter()
                    .find(|child| child.kind() == "simple_identifier")
            })
            .map(|child| text(child, source));
        let receiver = children(target)
            .into_iter()
            .next()
            .and_then(|child| receiver_name(child, source));
        if let Some(method) = method {
            let receiver_type = receiver.as_ref().and_then(|name| locals.get(name).cloned());
            extractor.raw_calls.push(RawCall {
                caller_nid: caller.to_owned(),
                callee: method.to_owned(),
                is_member_call: true,
                receiver: receiver.clone(),
                receiver_type,
                source_file: extractor.path.to_owned(),
                source_location: Some(format!("L{line}")),
                ..RawCall::default()
            });
        }
        return;
    }
    let Some(name) = Extractor::type_name(target, source)
        .or_else(|| (target.kind() == "simple_identifier").then(|| text(target, source)))
    else {
        return;
    };
    if let Some(local) = extractor.locals.get(name).cloned() {
        extractor.edges.push(crate::schema::Edge {
            source: caller.to_owned(),
            target: local,
            relation: "calls".to_owned(),
            context: Some("call".to_owned()),
            confidence: Confidence::Extracted,
            confidence_score: Some(1.0),
            source_file: extractor.path.to_owned(),
            source_location: Some(format!("L{line}")),
            weight: Some(1.0),
            ..crate::schema::Edge::default()
        });
        return;
    }
    extractor.raw_calls.push(RawCall {
        caller_nid: caller.to_owned(),
        callee: name.to_owned(),
        via_stub: extractor
            .nodes
            .iter()
            .any(|node| node.label == name && node.source_file.is_empty()),
        source_file: extractor.path.to_owned(),
        source_location: Some(format!("L{line}")),
        ..RawCall::default()
    });
}

fn reference(
    extractor: &mut Extractor<'_>,
    caller: &str,
    name: &str,
    line: usize,
    context: &str,
    plain_return: bool,
    owner: Option<&str>,
) {
    if name == "Self" {
        return;
    }
    let target = extractor
        .locals
        .get(name)
        .cloned()
        .or_else(|| {
            extractor
                .extensions
                .get(name)
                .and_then(|(id, declared)| (line >= *declared).then(|| id.clone()))
        })
        .unwrap_or_else(|| extractor.named(name));
    if target == caller || owner == Some(target.as_str()) {
        return;
    }
    let mut edge = crate::schema::Edge {
        source: caller.to_owned(),
        target,
        relation: "references".to_owned(),
        context: Some(context.to_owned()),
        source_file: extractor.path.to_owned(),
        source_location: Some(format!("L{line}")),
        weight: Some(1.0),
        ..crate::schema::Edge::default()
    };
    if plain_return {
        let mut metadata = serde_json::Map::new();
        metadata.insert(
            "swift_plain_return".to_owned(),
            serde_json::Value::Bool(true),
        );
        edge.metadata = Some(metadata);
    }
    extractor.edges.push(edge);
}

fn return_type(node: Node<'_>) -> Option<Node<'_>> {
    let mut seen_arrow = false;
    for child in children(node) {
        if child.kind() == "->" {
            seen_arrow = true;
            continue;
        }
        if seen_arrow {
            return Some(child);
        }
    }
    None
}
