// Ported from graphify/extractors/engine.py:2029-2034, graphify/extractors/engine.py:3299-3359
// and graphify/extractors/engine.py:3562-3863

use std::collections::{HashMap, HashSet};

use sha1::{Digest, Sha1};
use tree_sitter::Node;

use crate::ids::{make_id, normalize_id};
use crate::syntax::{children, text};

pub use crate::swift::receivers::{
    attribute_type_name, constructor_type, factory_call, operand_tail, receiver_name,
};

const TYPE_DECLS: [&str; 2] = ["class_declaration", "protocol_declaration"];
const TYPE_NAMES: [&str; 3] = ["simple_identifier", "type_identifier", "user_type"];
const MEMBER_CALLABLES: [&str; 2] = ["function_declaration", "protocol_function_declaration"];

pub fn declaration_keyword(node: Node) -> Option<&'static str> {
    children(node).into_iter().find_map(|child| {
        if child.is_named() {
            return None;
        }
        match child.kind() {
            "class" => Some("class"),
            "struct" => Some("struct"),
            "enum" => Some("enum"),
            "extension" => Some("extension"),
            "actor" => Some("actor"),
            _ => None,
        }
    })
}

pub fn type_decl_name<'t>(decl: Node<'t>, source: &'t str) -> &'t str {
    if let Some(name) = decl.child_by_field_name("name") {
        return text(name, source);
    }
    children(decl)
        .into_iter()
        .find(|child| TYPE_NAMES.contains(&child.kind()))
        .map(|child| text(child, source))
        .unwrap_or("")
}

pub fn function_name<'t>(node: Node<'t>, source: &'t str) -> Option<&'t str> {
    match node.kind() {
        "deinit_declaration" => Some("deinit"),
        "subscript_declaration" => Some("subscript"),
        _ => {
            if let Some(name) = node.child_by_field_name("name") {
                let written = text(name, source);
                if !written.is_empty() {
                    return Some(written);
                }
            }
            children(node)
                .into_iter()
                .find(|child| TYPE_NAMES.contains(&child.kind()))
                .map(|child| text(child, source))
                .filter(|name| !name.is_empty())
        }
    }
}

pub fn find_body(node: Node) -> Option<Node> {
    if let Some(body) = node.child_by_field_name("body") {
        return Some(body);
    }
    children(node).into_iter().find(|child| {
        matches!(
            child.kind(),
            "class_body" | "protocol_body" | "function_body" | "enum_class_body"
        )
    })
}

pub fn pre_scan(root: Node, source: &str) -> (HashSet<String>, HashSet<String>) {
    let mut protocols = HashSet::new();
    let mut classes = HashSet::new();
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        if node.kind() == "protocol_declaration" {
            let name = type_decl_name(node, source);
            if !name.is_empty() {
                protocols.insert(name.to_owned());
            }
        } else if node.kind() == "class_declaration"
            && matches!(
                declaration_keyword(node),
                Some("class" | "struct" | "enum" | "actor")
            )
        {
            let name = type_decl_name(node, source);
            if !name.is_empty() {
                classes.insert(name.to_owned());
            }
        }
        stack.extend(children(node));
    }
    (protocols, classes)
}

pub fn classify_base(
    name: &str,
    kind: Option<&str>,
    is_first: bool,
    protocols: &HashSet<String>,
    classes: &HashSet<String>,
) -> &'static str {
    if protocols.contains(name) {
        "implements"
    } else if classes.contains(name) {
        "inherits"
    } else if matches!(kind, Some("struct" | "enum" | "extension" | "actor")) {
        "implements"
    } else if is_first {
        "inherits"
    } else {
        "implements"
    }
}

pub fn user_type_name<'t>(node: Node<'t>, source: &'t str) -> Option<&'t str> {
    children(node)
        .into_iter()
        .find(|child| child.kind() == "type_identifier")
        .map(|child| text(child, source))
        .filter(|name| !name.is_empty())
}

pub fn receiver_type_name(node: Node, source: &str) -> Option<String> {
    match node.kind() {
        "user_type" => {
            let names: Vec<&str> = children(node)
                .into_iter()
                .filter(|child| child.kind() == "type_identifier")
                .map(|child| text(child, source))
                .collect();
            (!names.is_empty()).then(|| names.join("."))
        }
        "type_annotation" | "optional_type" | "implicitly_unwrapped_optional_type" => {
            children(node)
                .into_iter()
                .filter(Node::is_named)
                .find_map(|child| receiver_type_name(child, source))
        }
        _ => None,
    }
}

pub fn type_parameters_in_scope(node: Node, source: &str) -> HashSet<String> {
    let mut names = HashSet::new();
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
                    .find(|sub| sub.kind() == "type_identifier")
                    .map(|sub| text(sub, source))
                    .filter(|name| !name.is_empty())
                {
                    names.insert(name.to_owned());
                }
            }
        }
        scope = current.parent();
    }
    names
}

pub fn collect_type_refs(
    node: Option<Node>,
    source: &str,
    generic: bool,
    out: &mut Vec<(String, bool)>,
) {
    let Some(node) = node else {
        return;
    };
    let skip = type_parameters_in_scope(node, source);
    collect_type_refs_skip(node, source, generic, out, &skip);
}

fn collect_type_refs_skip(
    node: Node,
    source: &str,
    generic: bool,
    out: &mut Vec<(String, bool)>,
    skip: &HashSet<String>,
) {
    match node.kind() {
        "type_annotation" => {
            for child in children(node).into_iter().filter(Node::is_named) {
                collect_type_refs_skip(child, source, generic, out, skip);
            }
        }
        "user_type" => {
            if let Some(name) = children(node)
                .into_iter()
                .find(|child| child.kind() == "type_identifier")
                .map(|child| text(child, source))
                .filter(|name| !name.is_empty() && *name != "Self" && !skip.contains(*name))
            {
                out.push((name.to_owned(), generic));
            }
            for child in children(node) {
                if child.kind() != "type_arguments" {
                    continue;
                }
                for arg in children(child).into_iter().filter(Node::is_named) {
                    collect_type_refs_skip(arg, source, true, out, skip);
                }
            }
        }
        "type_identifier" => {
            let name = text(node, source);
            if !name.is_empty() && name != "Self" && !skip.contains(name) {
                out.push((name.to_owned(), generic));
            }
        }
        "optional_type"
        | "implicitly_unwrapped_optional_type"
        | "array_type"
        | "dictionary_type"
        | "tuple_type" => {
            for child in children(node).into_iter().filter(Node::is_named) {
                collect_type_refs_skip(child, source, generic, out, skip);
            }
        }
        _ if node.is_named() => {
            for child in children(node).into_iter().filter(Node::is_named) {
                collect_type_refs_skip(child, source, generic, out, skip);
            }
        }
        _ => {}
    }
}

pub fn property_type_node(node: Node) -> Option<Node> {
    children(node)
        .into_iter()
        .find(|child| child.kind() == "type_annotation")
}

pub fn property_name<'t>(node: Node<'t>, source: &'t str) -> Option<&'t str> {
    for child in children(node) {
        if child.kind() == "pattern"
            && let Some(name) = children(child)
                .into_iter()
                .find(|sub| sub.kind() == "simple_identifier")
                .map(|sub| text(sub, source))
        {
            return Some(name);
        }
        if child.kind() == "simple_identifier" {
            return Some(text(child, source));
        }
    }
    None
}

pub fn member_nid(
    class_nid: &str,
    member: Node,
    name: &str,
    source: &str,
    cache: &mut HashMap<(String, String), HashMap<String, HashSet<String>>>,
    file_groups: &mut Option<HashMap<String, HashSet<String>>>,
) -> String {
    let mut owner = member.parent();
    while owner.is_some_and(|node| !TYPE_DECLS.contains(&node.kind())) {
        owner = owner.and_then(|node| node.parent());
    }
    let Some(owner) = owner else {
        return make_id(&[class_nid, name]);
    };
    let owner_name = type_decl_name(owner, source).to_owned();
    let key = (class_nid.to_owned(), owner_name.clone());
    if !cache.contains_key(&key) {
        if file_groups.is_none() {
            *file_groups = Some(scan_member_names(owner, source));
        }
        let by_owner = file_groups.as_ref();
        let mut names: HashMap<String, HashSet<String>> = HashMap::new();
        if let Some(texts) = by_owner.and_then(|groups| groups.get(&owner_name)) {
            for text in texts {
                names
                    .entry(make_id(&[class_nid, text]))
                    .or_default()
                    .insert(text.clone());
            }
        }
        names.retain(|_, group| group.len() >= 2);
        cache.insert(key.clone(), names);
    }
    let groups = cache.get(&key);
    salted_nid(&make_id(&[class_nid, name]), name, groups)
}

fn scan_member_names(owner: Node, source: &str) -> HashMap<String, HashSet<String>> {
    let mut root = owner;
    while let Some(parent) = root.parent() {
        root = parent;
    }
    let mut by_owner: HashMap<String, HashSet<String>> = HashMap::new();
    let mut stack = vec![(root, None)];
    while let Some((node, decl)) = stack.pop() {
        if MEMBER_CALLABLES.contains(&node.kind()) {
            let written = function_name(node, source).unwrap_or("");
            if let Some(decl) = decl
                && !written.is_empty()
                && !normalize_id(written).is_empty()
            {
                by_owner
                    .entry(type_decl_name(decl, source).to_owned())
                    .or_default()
                    .insert(written.to_owned());
            }
            continue;
        }
        let next_decl = if TYPE_DECLS.contains(&node.kind()) {
            Some(node)
        } else {
            decl
        };
        stack.extend(children(node).into_iter().map(|child| (child, next_decl)));
    }
    by_owner
}

fn salted_nid(
    plain: &str,
    name: &str,
    groups: Option<&HashMap<String, HashSet<String>>>,
) -> String {
    let Some(names) = groups.and_then(|groups| groups.get(plain)) else {
        return plain.to_owned();
    };
    if names.len() < 2 {
        return plain.to_owned();
    }
    let public: Vec<&String> = names.iter().filter(|item| !item.starts_with('_')).collect();
    if public.len() == 1 && public[0] == name {
        return plain.to_owned();
    }
    let salt = Sha1::digest(name.as_bytes())
        .iter()
        .take(3)
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    make_id(&[plain, &salt])
}
