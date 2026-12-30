// Ported from graphify/extractors/engine.py:14540-14610 and graphify/extractors/engine.py:15680-15840

use tree_sitter::Node;

use crate::schema::{Confidence, RawCall};
use crate::swift::Extractor;
use crate::syntax::{children, line, text, walk_below};

pub fn extract(extractor: &mut Extractor<'_>) {
    let bodies = std::mem::take(&mut extractor.bodies);
    for body in &bodies {
        type_refs(extractor, body.node, &body.caller);
        call_sites(extractor, body.node, &body.caller);
    }
    extractor.bodies = bodies;
}

fn type_refs(extractor: &mut Extractor<'_>, node: Node<'_>, caller: &str) {
    for child in children(node) {
        if child.kind() == "parameter"
            && let Some(name) = Extractor::type_name(child, extractor.source)
        {
            reference(
                extractor,
                caller,
                name,
                line(child),
                "parameter_type",
                false,
            );
        }
    }
    if let Some(returned) = return_type(node)
        && let Some(name) = Extractor::type_name(returned, extractor.source)
    {
        let plain = returned.kind() == "user_type";
        reference(extractor, caller, name, line(node), "return_type", plain);
    }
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
            .find(|child| child.kind() == "simple_identifier")
            .map(|child| text(child, source));
        if let Some(method) = method {
            let receiver_type = receiver.and_then(|name| locals.get(name).cloned());
            extractor.raw_calls.push(RawCall {
                caller_nid: caller.to_owned(),
                callee: method.to_owned(),
                is_member_call: true,
                receiver: receiver.map(str::to_owned),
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
) {
    let target = extractor
        .locals
        .get(name)
        .cloned()
        .unwrap_or_else(|| extractor.named(name));
    if target == caller {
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
