// Ported from graphify/extractors/resolution.py:2762-2894 and graphify/extractors/resolution.py:2941-2990

use tree_sitter::Node;

use crate::schema::{Edge, Node as GraphNode};
use crate::syntax::{children, text};

const PRIMITIVES: [&str; 13] = [
    "string",
    "number",
    "boolean",
    "any",
    "unknown",
    "void",
    "never",
    "object",
    "null",
    "undefined",
    "bigint",
    "symbol",
    "this",
];

pub fn extract(root: Node, source: &str, path: &str, nodes: &[GraphNode], edges: &mut Vec<Edge>) {
    walk(root, source, path, None, nodes, edges);
}

fn walk(
    node: Node,
    source: &str,
    path: &str,
    owner: Option<&str>,
    nodes: &[GraphNode],
    edges: &mut Vec<Edge>,
) {
    let next_owner = declaration_id(node, source, path, owner, nodes);
    if matches!(
        node.kind(),
        "class_declaration" | "abstract_class_declaration" | "interface_declaration"
    ) && let Some(id) = next_owner.as_deref().or(owner)
    {
        emit_member_refs(node, source, path, id, nodes, edges);
    }
    for child in children(node) {
        walk(
            child,
            source,
            path,
            next_owner.as_deref().or(owner),
            nodes,
            edges,
        );
    }
}

fn declaration_id(
    node: Node,
    source: &str,
    path: &str,
    owner: Option<&str>,
    nodes: &[GraphNode],
) -> Option<String> {
    let name = node
        .child_by_field_name("name")
        .map(|name| text(name, source))?;
    let label_method = format!(".{name}()");
    let label_fn = format!("{name}()");
    nodes.iter().find_map(|item| {
        if item.source_file != path.into() {
            return None;
        }
        if (item.label.as_ref() == name
            || item.label.as_ref() == label_method
            || item.label.as_ref() == label_fn)
            && (owner.is_none()
                || item.id.contains(owner.unwrap_or(""))
                || item.label == name.into())
        {
            return Some(item.id.to_string());
        }
        None
    })
}

fn emit_refs(node: Node, source: &str, path: &str, owner_id: &str, edges: &mut Vec<Edge>) {
    let mut refs = Vec::new();
    collect_decl_refs(node, source, &mut refs);
    let line = node.start_position().row + 1;
    for (name, context) in refs {
        let target = crate::ids::make_id(&[&name]);
        if target != owner_id {
            edges.push(Edge {
                source: owner_id.to_owned().into(),
                target: target.into(),
                relation: "references".to_owned().into(),
                context: Some(context),
                source_file: path.to_owned().into(),
                source_location: Some(format!("L{line}")),
                weight: Some(1.0),
                ..Edge::default()
            });
        }
    }
}

fn emit_member_refs(
    node: Node,
    source: &str,
    path: &str,
    owner_id: &str,
    nodes: &[GraphNode],
    edges: &mut Vec<Edge>,
) {
    let Some(body) = node.child_by_field_name("body") else {
        return;
    };
    for member in children(body) {
        if !matches!(
            member.kind(),
            "method_definition"
                | "method_signature"
                | "abstract_method_signature"
                | "property_signature"
                | "public_field_definition"
                | "field_definition"
        ) {
            continue;
        }
        let owner = if member.kind() == "property_signature"
            || member.kind() == "public_field_definition"
            || member.kind() == "field_definition"
        {
            owner_id.to_owned()
        } else {
            declaration_id(member, source, path, Some(owner_id), nodes)
                .unwrap_or_else(|| owner_id.to_owned())
        };
        emit_refs(member, source, path, &owner, edges);
    }
}

fn collect_decl_refs(node: Node, source: &str, out: &mut Vec<(String, String)>) {
    if let Some(params) = node.child_by_field_name("parameters") {
        for param in children(params) {
            if matches!(param.kind(), "required_parameter" | "optional_parameter")
                && let Some(ty) = param.child_by_field_name("type")
            {
                collect_types(ty, source, false, out, "parameter_type");
            }
        }
    }
    if let Some(ret) = node.child_by_field_name("return_type") {
        collect_types(ret, source, false, out, "return_type");
    }
    if matches!(
        node.kind(),
        "public_field_definition" | "property_signature" | "field_definition"
    ) {
        for child in children(node) {
            if child.kind() == "type_annotation" {
                collect_types(child, source, false, out, "field");
            }
        }
    }
}

fn collect_types(
    node: Node,
    source: &str,
    generic: bool,
    out: &mut Vec<(String, String)>,
    role: &str,
) {
    match node.kind() {
        "type_annotation" => {
            for child in children(node) {
                if child.is_named() {
                    collect_types(child, source, generic, out, role);
                }
            }
        }
        "type_identifier" | "identifier" => {
            let name = text(node, source);
            push_name(name, generic, role, out);
        }
        "nested_type_identifier" => {
            let name = text(node, source).rsplit('.').next().unwrap_or("");
            push_name(name, true, role, out);
        }
        "generic_type" => {
            if let Some(name) = node.child_by_field_name("name") {
                let text_name = text(name, source).rsplit('.').next().unwrap_or("");
                push_name(text_name, generic, role, out);
            }
            for child in children(node) {
                if child.kind() == "type_arguments" {
                    for sub in children(child) {
                        if sub.is_named() {
                            collect_types(sub, source, true, out, role);
                        }
                    }
                }
            }
        }
        _ => {
            if node.is_named() {
                for child in children(node) {
                    if child.is_named() {
                        collect_types(child, source, generic, out, role);
                    }
                }
            }
        }
    }
}

fn push_name(name: &str, generic: bool, role: &str, out: &mut Vec<(String, String)>) {
    if !name.is_empty() && !PRIMITIVES.contains(&name) {
        out.push((
            name.to_owned(),
            if generic {
                "generic_arg".to_owned()
            } else {
                role.to_owned()
            },
        ));
    }
}
