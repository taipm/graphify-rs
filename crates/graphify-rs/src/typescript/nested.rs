// Ported from graphify/extractors/engine.py:8440-8470 and graphify/extractors/engine.py:9048-9065

use tree_sitter::Node;

use crate::ids::{make_id, normalize_id};
use crate::syntax::{children, field_text, line, text};
use crate::typescript::Extractor;

const FUNCTION_TYPES: [&str; 2] = ["function_declaration", "generator_function_declaration"];
const FUNCTION_VALUES: [&str; 4] = [
    "arrow_function",
    "function_expression",
    "function",
    "generator_function",
];

impl<'t> Extractor<'t> {
    pub(super) fn nested(&mut self, body: Node<'t>, owner: &str) {
        for child in children(body) {
            self.nested_walk(child, owner);
        }
    }

    fn nested_walk(&mut self, node: Node<'t>, owner: &str) {
        if FUNCTION_TYPES.contains(&node.kind()) {
            if let Some(name) = field_text(node, "name", self.source) {
                self.nested_function(node, owner, name);
            }
            return;
        }
        if node.kind() == "lexical_declaration" || node.kind() == "variable_declaration" {
            for child in children(node) {
                if child.kind() != "variable_declarator" {
                    continue;
                }
                let Some(name_node) = child.child_by_field_name("name") else {
                    continue;
                };
                if name_node.kind() != "identifier" {
                    continue;
                }
                let Some(value) = child.child_by_field_name("value").map(unwrap_value) else {
                    continue;
                };
                if FUNCTION_VALUES.contains(&value.kind()) {
                    self.scoped_callable(child, owner, text(name_node, self.source));
                }
            }
        }
        if FUNCTION_VALUES.contains(&node.kind()) {
            if let Some(body) = node.child_by_field_name("body") {
                self.nested(body, owner);
            }
            return;
        }
        for child in children(node) {
            self.nested_walk(child, owner);
        }
    }

    fn nested_function(&mut self, node: Node<'t>, owner: &str, name: &str) {
        if normalize_id(name).is_empty() {
            return;
        }
        let line = line(node);
        let id = make_id(&[owner, name]);
        self.add_node(&id, &format!("{name}()"), line, true, false);
        self.add_edge(owner, &id, "contains", line, None);
        if let Some(body) = node.child_by_field_name("body") {
            self.nested(body, &id);
            self.bodies.push((id, body));
        }
    }

    fn scoped_callable(&mut self, node: Node<'t>, owner: &str, name: &str) {
        if normalize_id(name).is_empty() {
            return;
        }
        let line = line(node);
        let base = make_id(&[owner, name]);
        let id = make_id(&[
            &base,
            &crate::ids::decl_salt(&format!("typescript_local:{name}")),
        ]);
        self.add_node(&id, &format!("{name}()"), line, true, false);
        if let Some(slot) = self.node_mut(&id) {
            let mut metadata = serde_json::Map::new();
            metadata.insert(
                "kind".to_owned(),
                serde_json::Value::String("ts_scoped_callable".to_owned()),
            );
            slot.metadata = Some(metadata);
        }
        self.add_edge(owner, &id, "contains", line, None);
        let value = node
            .child_by_field_name("value")
            .map(unwrap_value)
            .unwrap_or(node);
        if let Some(body) = value.child_by_field_name("body") {
            self.nested(body, &id);
            self.bodies.push((id, body));
        }
    }
}

fn unwrap_value(mut node: Node) -> Node {
    while matches!(node.kind(), "as_expression" | "satisfies_expression") {
        let Some(inner) = crate::syntax::named_children(node).into_iter().next() else {
            break;
        };
        node = inner;
    }
    node
}
