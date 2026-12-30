// Ported from graphify/extractors/engine.py:2079-2187

use std::collections::{HashMap, HashSet};

use tree_sitter::Node;

use crate::ids::{make_id, short_salt};
use crate::python::definitions::undecorated;
use crate::syntax::{field_text, named_children};

pub fn underscore_groups(root: Node, source: &str, stem: &str) -> HashMap<String, HashSet<String>> {
    let mut groups: HashMap<String, HashSet<String>> = HashMap::new();
    let mut classes = Vec::new();
    for child in named_children(root).into_iter().map(undecorated) {
        if let Some(alias) = alias_name(child, source) {
            groups
                .entry(make_id(&[stem, &alias]))
                .or_default()
                .insert(alias);
        } else if child.kind() == "function_definition" {
            if let Some(name) = field_text(child, "name", source) {
                groups
                    .entry(make_id(&[stem, name]))
                    .or_default()
                    .insert(name.to_owned());
            }
        } else if child.kind() == "class_definition" {
            let Some(name) = field_text(child, "name", source) else {
                continue;
            };
            groups
                .entry(make_id(&[stem, name]))
                .or_default()
                .insert(name.to_owned());
            if let Some(body) = child.child_by_field_name("body") {
                classes.push((name.to_owned(), body));
            }
        }
    }
    let module_groups: HashMap<String, HashSet<String>> = groups
        .iter()
        .filter(|(_, names)| names.len() >= 2)
        .map(|(id, names)| (id.clone(), names.clone()))
        .collect();
    for (class_name, body) in classes {
        let class_id = salted(&make_id(&[stem, &class_name]), &class_name, &module_groups);
        for member in named_children(body).into_iter().map(undecorated) {
            if member.kind() != "function_definition" {
                continue;
            }
            if let Some(name) = field_text(member, "name", source) {
                groups
                    .entry(make_id(&[&class_id, name]))
                    .or_default()
                    .insert(name.to_owned());
            }
        }
    }
    groups
        .into_iter()
        .filter(|(_, names)| names.len() >= 2)
        .collect()
}

pub fn salted(plain: &str, name: &str, groups: &HashMap<String, HashSet<String>>) -> String {
    let Some(names) = groups.get(plain) else {
        return plain.to_owned();
    };
    if names.len() < 2 {
        return plain.to_owned();
    }
    let public: Vec<&String> = names.iter().filter(|name| !name.starts_with('_')).collect();
    if public.len() == 1 && public[0] == name {
        return plain.to_owned();
    }
    make_id(&[plain, &short_salt(name)])
}

fn alias_name(statement: Node, source: &str) -> Option<String> {
    if statement.kind() == "type_alias_statement" {
        let left = statement.child_by_field_name("left")?;
        let name = crate::syntax::text(left, source)
            .split('[')
            .next()
            .unwrap_or_default()
            .trim();
        return name
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_')
            .then(|| name.to_owned())
            .filter(|name| !name.is_empty());
    }
    None
}
