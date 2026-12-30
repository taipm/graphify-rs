use std::collections::HashMap;
use std::path::Path;

use crate::schema::FileExtraction;

pub(super) struct PropertyIndex {
    types: HashMap<(String, String), String>,
    properties: HashMap<(String, String), (String, String)>,
}

impl PropertyIndex {
    pub(super) fn new(
        root: &Path,
        corpus: &FileExtraction,
        pending: &[crate::schema::RawCall],
    ) -> Self {
        if !pending.iter().any(|call| {
            call.receiver
                .as_deref()
                .is_some_and(|receiver| receiver.contains('.') && !receiver.starts_with("this."))
                || call.receiver.as_deref().is_some_and(|receiver| {
                    receiver.starts_with("this.") && receiver.matches('.').count() > 1
                })
        }) {
            return Self {
                types: HashMap::new(),
                properties: HashMap::new(),
            };
        }
        let generation = crate::resolve::ts_parse::generation();
        let mut types = HashMap::new();
        for node in &corpus.nodes {
            if node.source_file.ends_with(".ts") || node.source_file.ends_with(".tsx") {
                types.insert(
                    (node.source_file.to_string(), node.label.to_string()),
                    node.id.to_string(),
                );
            }
        }
        let mut properties = HashMap::new();
        for path in crate::resolve::ts_imports::js_files(corpus) {
            if !(path.ends_with(".ts") || path.ends_with(".tsx")) {
                continue;
            }
            crate::resolve::ts_parse::enter(generation);
            let Some(source) = crate::resolve::ts_parse::read_source(root, &path) else {
                continue;
            };
            let Some(tree) = crate::resolve::ts_parse::parse(&path, &source) else {
                continue;
            };
            collect_properties(tree.root_node(), &source, &path, &types, &mut properties);
        }
        Self { types, properties }
    }

    pub(super) fn walk(&self, file: &str, type_name: &str, receiver: &str) -> Option<String> {
        let mut current_file = file.to_owned();
        let mut current_type = type_name.to_owned();
        let hops: Vec<&str> = if let Some(rest) = receiver.strip_prefix("this.") {
            rest.split('.').skip(1).collect()
        } else if receiver.contains('.') {
            receiver.split('.').skip(1).collect()
        } else {
            return self.type_id(&current_file, &current_type);
        };
        for hop in hops {
            let owner = self
                .types
                .get(&(current_file.clone(), current_type.clone()))?;
            let (next_type, next_file) = self.properties.get(&(owner.clone(), hop.to_owned()))?;
            current_type = next_type.clone();
            current_file = next_file.clone();
        }
        self.type_id(&current_file, &current_type)
            .or_else(|| self.unique_type(&current_type))
    }

    fn type_id(&self, file: &str, name: &str) -> Option<String> {
        self.types.get(&(file.to_owned(), name.to_owned())).cloned()
    }

    fn unique_type(&self, name: &str) -> Option<String> {
        let mut found = None;
        for ((_, label), id) in &self.types {
            if label == name {
                if found.is_some() {
                    return None;
                }
                found = Some(id.clone());
            }
        }
        found
    }
}

fn collect_properties(
    root: tree_sitter::Node,
    source: &str,
    path: &str,
    types: &HashMap<(String, String), String>,
    properties: &mut HashMap<(String, String), (String, String)>,
) {
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        let body = match node.kind() {
            "interface_declaration" => node.child_by_field_name("body"),
            "type_alias_declaration" => node
                .child_by_field_name("value")
                .filter(|value| value.kind() == "object_type"),
            _ => None,
        };
        if let Some(body) = body
            && let Some(name) = node.child_by_field_name("name")
            && let Some(owner) = types.get(&(
                path.to_owned(),
                crate::syntax::text(name, source).to_owned(),
            ))
        {
            for member in crate::syntax::named_children(body) {
                if member.kind() != "property_signature" {
                    continue;
                }
                let Some(property) = member.child_by_field_name("name") else {
                    continue;
                };
                let Some(annotation) = member.child_by_field_name("type") else {
                    continue;
                };
                let Some(type_name) = bare_type(annotation, source) else {
                    continue;
                };
                properties.insert(
                    (
                        owner.clone(),
                        crate::syntax::text(property, source).to_owned(),
                    ),
                    (type_name, path.to_owned()),
                );
            }
        }
        for child in crate::syntax::children(node) {
            stack.push(child);
        }
    }
}

fn bare_type(annotation: tree_sitter::Node, source: &str) -> Option<String> {
    let named = crate::syntax::named_children(annotation);
    match named.as_slice() {
        [only] if only.kind() == "type_identifier" => {
            Some(crate::syntax::text(*only, source).to_owned())
        }
        _ => None,
    }
}
