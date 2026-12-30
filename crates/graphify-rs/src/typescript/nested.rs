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
        self.nested_named(body, owner, true);
    }

    fn nested_named(&mut self, body: Node<'t>, owner: &str, named: bool) {
        for child in children(body) {
            self.nested_walk(child, owner, named);
        }
    }

    fn nested_walk(&mut self, node: Node<'t>, owner: &str, named: bool) {
        if FUNCTION_TYPES.contains(&node.kind()) {
            if let Some(name) = field_text(node, "name", self.source) {
                self.nested_function(node, owner, name);
            }
            return;
        }
        // Direct `const` callables only. A `let`/`var`, or a const nested in a
        // block or anonymous callback, stays with the enclosing caller.
        if named
            && node.kind() == "lexical_declaration"
            && node.child(0).is_some_and(|child| child.kind() == "const")
            && node.parent().is_some_and(|parent| {
                parent.kind() == "statement_block" || parent.kind() == "program"
            })
        {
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
            return;
        }
        if FUNCTION_VALUES.contains(&node.kind()) {
            if let Some(body) = node.child_by_field_name("body") {
                // Anonymous callbacks keep the enclosing caller. Their local
                // consts stay anonymous; nested function declarations do not.
                self.nested_named(body, owner, false);
            }
            return;
        }
        for child in children(node) {
            self.nested_walk(child, owner, named);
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
            self.nested_named(body, &id, true);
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
            self.nested_named(body, &id, true);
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
