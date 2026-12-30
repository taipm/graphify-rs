// Ported from graphify/extractors/rust.py:437-478 and graphify/extractors/rust.py:510-645

use std::collections::{BTreeSet, HashMap, HashSet};

use tree_sitter::Node;

use crate::ids::make_id;
use crate::rust::syntax::{children, field_text, text};
use crate::rust::types::{Role, collect_type_refs};

const TYPE_ITEMS: [&str; 5] = [
    "struct_item",
    "enum_item",
    "trait_item",
    "union_item",
    "type_item",
];

#[derive(Debug, Default)]
pub struct Census<'t> {
    pub defined_types: HashSet<&'t str>,
    pub referable_types: HashSet<&'t str>,
    pub inline_modules: HashSet<&'t str>,
    impl_names: HashMap<usize, &'t str>,
    items: HashMap<String, BTreeSet<Item<'t>>>,
    members: HashMap<String, BTreeSet<&'t str>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Item<'t> {
    name: &'t str,
    kind: ItemKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum ItemKind {
    Declared,
    Implemented,
    Value,
}

pub fn is_type_item(kind: &str) -> bool {
    TYPE_ITEMS.contains(&kind)
}

impl<'t> Census<'t> {
    pub fn new(root: Node<'t>, source: &'t str, stem: &str) -> Self {
        let mut census = Self::default();
        census.scan_names(root, source);
        census.scan_items(root, source, stem);
        census.referable_types = census
            .items
            .values()
            .flat_map(|items| {
                items
                    .iter()
                    .filter(|item| item.kind == ItemKind::Declared)
                    .filter(|declared| {
                        !items.contains(&Item {
                            name: declared.name,
                            kind: ItemKind::Value,
                        })
                    })
            })
            .map(|item| item.name)
            .collect();
        census
    }

    pub fn impl_name(&self, item: Node, written: &'t str) -> &'t str {
        self.impl_names
            .get(&item.start_byte())
            .copied()
            .unwrap_or(written)
    }

    pub fn item_needs_salt(&self, id: &str, name: &str) -> bool {
        let Some(items) = self.items.get(id) else {
            return false;
        };
        let names: BTreeSet<&str> = items.iter().map(|item| item.name).collect();
        let mut declared = items
            .iter()
            .filter(|item| item.kind == ItemKind::Declared)
            .map(|item| item.name);
        let sole_declaration = declared.next() == Some(name) && declared.next().is_none();
        names.len() >= 2 && names.contains(name) && !sole_declaration
    }

    pub fn member_needs_salt(&self, impl_id: &str, name: &str) -> bool {
        self.members
            .get(&make_id(&[impl_id, name]))
            .is_some_and(|names| names.len() >= 2 && names.contains(name))
    }

    fn scan_names(&mut self, root: Node<'t>, source: &'t str) {
        let mut stack = vec![root];
        while let Some(node) = stack.pop() {
            if let Some(name) = field_text(node, "name", source) {
                if is_type_item(node.kind()) {
                    self.defined_types.insert(name);
                } else if node.kind() == "mod_item" && node.child_by_field_name("body").is_some() {
                    self.inline_modules.insert(name);
                }
            }
            stack.extend(children(node));
        }
    }

    fn scan_items(&mut self, root: Node<'t>, source: &'t str, stem: &str) {
        let mut stack = vec![root];
        while let Some(node) = stack.pop() {
            match node.kind() {
                "use_declaration" => {}
                "impl_item" => self.scan_impl(node, source, stem),
                "function_item" | "function_signature_item" | "static_item" | "const_item" => {
                    self.record(node, ItemKind::Value, source, stem);
                }
                kind if is_type_item(kind) => {
                    self.record(node, ItemKind::Declared, source, stem);
                }
                _ => stack.extend(children(node)),
            }
        }
    }

    fn record(&mut self, node: Node<'t>, kind: ItemKind, source: &'t str, stem: &str) {
        let Some(name) = field_text(node, "name", source) else {
            return;
        };
        if name == "_" && matches!(node.kind(), "static_item" | "const_item") {
            return;
        }
        self.items
            .entry(make_id(&[stem, name]))
            .or_default()
            .insert(Item { name, kind });
    }

    fn scan_impl(&mut self, node: Node<'t>, source: &'t str, stem: &str) {
        let Some(implementor) = node.child_by_field_name("type") else {
            return;
        };
        let written = text(implementor, source).trim();
        let name = collect_type_refs(implementor, source, &HashSet::new(), &HashSet::new())
            .iter()
            .find(|type_ref| type_ref.role == Role::Type)
            .map_or(written, |type_ref| type_ref.name);
        let impl_id = make_id(&[stem, written]);
        self.items.entry(impl_id.clone()).or_default().insert(Item {
            name,
            kind: ItemKind::Implemented,
        });
        self.impl_names.insert(node.start_byte(), name);
        let members = node.child_by_field_name("body").map(children);
        for member in members.unwrap_or_default() {
            if !matches!(
                member.kind(),
                "function_item" | "function_signature_item" | "static_item" | "const_item"
            ) {
                continue;
            }
            if let Some(name) = field_text(member, "name", source).filter(|name| *name != "_") {
                self.members
                    .entry(make_id(&[&impl_id, name]))
                    .or_default()
                    .insert(name);
            }
        }
    }
}
