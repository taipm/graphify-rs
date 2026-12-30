// Ported from graphify/extractors/rust.py:56-216 and graphify/extractors/rust.py:397-415

use std::collections::HashSet;

use tree_sitter::Node;

use crate::rust::names::BUILTIN_TYPES;
use crate::rust::syntax::{child_of_kind, last_segment, named_children, qualifier_type, text};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Type,
    GenericArgument,
}

#[derive(Debug, Clone, Copy)]
pub struct TypeRef<'t> {
    pub name: &'t str,
    pub role: Role,
}

pub fn collect_type_refs<'t>(
    root: Node<'t>,
    source: &'t str,
    local_types: &HashSet<&str>,
    type_params: &HashSet<&str>,
) -> Vec<TypeRef<'t>> {
    let mut refs = Vec::new();
    let mut keep = |name: &'t str, bare: bool, role: Role| {
        let placeholder = bare && type_params.contains(name);
        let builtin = BUILTIN_TYPES.contains(&name) && !local_types.contains(name);
        if !name.is_empty() && !placeholder && !builtin {
            refs.push(TypeRef { name, role });
        }
    };
    let mut stack = vec![(root, Role::Type)];
    while let Some((node, role)) = stack.pop() {
        let nested: Vec<(Node, Role)> = match node.kind() {
            "primitive_type" => continue,
            "type_identifier" | "scoped_type_identifier" => {
                let bare = node.kind() == "type_identifier";
                keep(path_tail(text(node, source)), bare, role);
                continue;
            }
            "generic_type" => {
                if let Some(name) = node.child_by_field_name("type") {
                    let bare = name.kind() == "type_identifier";
                    keep(path_tail(text(name, source)), bare, role);
                }
                child_of_kind(node, "type_arguments")
                    .map(named_children)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|argument| (argument, Role::GenericArgument))
                    .collect()
            }
            _ => named_children(node)
                .into_iter()
                .map(|child| (child, role))
                .collect(),
        };
        stack.extend(nested.into_iter().rev());
    }
    refs
}

fn path_tail(path: &str) -> &str {
    path.rsplit("::").next().unwrap_or(path)
}

pub fn names_the_trait(bound: Node, index: usize, role: Role) -> bool {
    let bound = match bound.kind() {
        "higher_ranked_trait_bound" => bound.child_by_field_name("type").unwrap_or(bound),
        _ => bound,
    };
    index == 0 && role == Role::Type && bound.kind() != "function_type"
}

pub fn type_params_in_scope<'t>(item: Node<'t>, source: &'t str) -> HashSet<&'t str> {
    let owner = item
        .parent()
        .filter(|body| body.kind() == "declaration_list")
        .and_then(|body| body.parent())
        .filter(|owner| matches!(owner.kind(), "impl_item" | "trait_item"));
    [Some(item), owner]
        .into_iter()
        .flatten()
        .filter_map(|item| item.child_by_field_name("type_parameters"))
        .flat_map(named_children)
        .filter(|param| matches!(param.kind(), "type_parameter" | "const_parameter"))
        .filter_map(|param| param.child_by_field_name("name"))
        .map(|name| text(name, source))
        .collect()
}

pub fn simple_generic_impl_key(item: Node, source: &str) -> Option<String> {
    let constrained = item.child_by_field_name("trait").is_some()
        || child_of_kind(item, "where_clause").is_some();
    let owner_type = item
        .child_by_field_name("type")
        .filter(|owner| !constrained && owner.kind() == "generic_type")?;
    let mut names: Vec<&str> = Vec::new();
    for parameter in named_children(item.child_by_field_name("type_parameters")?) {
        let parts = named_children(parameter);
        let [name] = parts.as_slice() else {
            return None;
        };
        let spelled = text(*name, source);
        if parameter.kind() != "type_parameter"
            || name.kind() != "type_identifier"
            || names.contains(&spelled)
        {
            return None;
        }
        names.push(spelled);
    }
    let owner = owner_type
        .child_by_field_name("type")
        .filter(|owner| owner.kind() == "type_identifier")?;
    let arguments = named_children(child_of_kind(owner_type, "type_arguments")?);
    let same_parameters = arguments
        .iter()
        .map(|argument| (argument.kind() == "type_identifier").then(|| text(*argument, source)))
        .eq(names.iter().copied().map(Some));
    (same_parameters && !names.is_empty())
        .then(|| format!("{}/{}", text(owner, source), names.len()))
}

pub fn return_type(function: Node, source: &str, self_type: Option<&str>) -> Option<String> {
    let declared = function.child_by_field_name("return_type").filter(|node| {
        matches!(
            node.kind(),
            "type_identifier" | "scoped_type_identifier" | "generic_type" | "reference_type"
        )
    })?;
    let named = match qualifier_type(text(declared, source))? {
        name if name == "Self" => last_segment(self_type?),
        name => name,
    };
    (!named.is_empty() && !BUILTIN_TYPES.contains(&named.as_str())).then_some(named)
}
