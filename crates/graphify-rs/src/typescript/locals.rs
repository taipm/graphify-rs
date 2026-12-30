// Ported from graphify/extractors/engine.py:8393-8600 and graphify/extractors/engine.py:8440-8535

use tree_sitter::Node;

use crate::ids::{decl_salt, make_id, normalize_id};
use crate::syntax::{children, field_text, line, named_children, text};
use crate::typescript::Extractor;

const FUNCTION_VALUES: [&str; 4] = [
    "arrow_function",
    "function_expression",
    "function",
    "generator_function",
];

impl<'t> Extractor<'t> {
    pub(super) fn scan_nested(&mut self, body: Node<'t>, owner: &str) {
        self.scan_direct_callables(body, owner);
        for child in named_children(body) {
            if matches!(
                child.kind(),
                "function_declaration" | "generator_function_declaration"
            ) {
                self.nested_function(child, owner);
            } else if child.kind() == "statement_block" || child.kind() == "export_statement" {
                self.scan_nested(child, owner);
            } else {
                for nested in named_children(child) {
                    if matches!(
                        nested.kind(),
                        "function_declaration" | "generator_function_declaration"
                    ) {
                        self.nested_function(nested, owner);
                    }
                }
            }
        }
    }

    fn nested_function(&mut self, node: Node<'t>, owner: &str) {
        let Some(name) = field_text(node, "name", self.source) else {
            return;
        };
        if normalize_id(name).is_empty() {
            return;
        }
        let id = make_id(&[owner, name]);
        let line = line(node);
        self.add_node(&id, &format!("{name}()"), line);
        if let Some(slot) = self.node_mut(&id) {
            slot.callable = true;
        }
        self.add_edge(owner, &id, "contains", line, None);
        if let Some(body) = node.child_by_field_name("body") {
            self.bodies.push((id.clone(), body));
            self.scan_nested(body, &id);
        }
    }

    fn scan_direct_callables(&mut self, body: Node<'t>, owner: &str) {
        if body.kind() != "statement_block" {
            self.returned_object_methods(body, owner);
            return;
        }
        let mut returned = Vec::new();
        for statement in named_children(body) {
            if statement.kind() == "lexical_declaration"
                && children(statement)
                    .first()
                    .is_some_and(|child| child.kind() == "const")
            {
                for declaration in named_children(statement) {
                    if declaration.kind() != "variable_declarator" {
                        continue;
                    }
                    let Some(name_node) = declaration.child_by_field_name("name") else {
                        continue;
                    };
                    let Some(function) = declaration.child_by_field_name("value") else {
                        continue;
                    };
                    if name_node.kind() != "identifier"
                        || !FUNCTION_VALUES.contains(&function.kind())
                    {
                        continue;
                    }
                    let name = text(name_node, self.source);
                    self.emit_scoped(owner, name, line(declaration), "contains", function);
                }
            }
            if statement.kind() == "return_statement" {
                returned.extend(named_children(statement));
            }
        }
        if returned.len() == 1 {
            self.returned_object_methods(returned[0], owner);
        }
    }

    fn returned_object_methods(&mut self, mut object: Node<'t>, owner: &str) {
        while object.kind() == "parenthesized_expression" {
            let named = named_children(object);
            if named.len() != 1 {
                return;
            }
            object = named[0];
        }
        if object.kind() != "object" {
            return;
        }
        for member in named_children(object) {
            let (name_node, function) = if member.kind() == "method_definition" {
                (member.child_by_field_name("name"), Some(member))
            } else if member.kind() == "pair" {
                let function = member.child_by_field_name("value");
                if function.is_none_or(|value| !FUNCTION_VALUES.contains(&value.kind())) {
                    continue;
                }
                (member.child_by_field_name("key"), function)
            } else {
                continue;
            };
            let Some(name_node) = name_node.filter(|node| node.kind() == "property_identifier")
            else {
                continue;
            };
            let Some(function) = function else {
                continue;
            };
            self.emit_scoped(
                owner,
                text(name_node, self.source),
                line(member),
                "method",
                function,
            );
        }
    }

    fn emit_scoped(
        &mut self,
        owner: &str,
        name: &str,
        line: usize,
        relation: &str,
        function: Node<'t>,
    ) {
        if normalize_id(name).is_empty() {
            return;
        }
        let kind = if relation == "contains" {
            "local"
        } else {
            "returned"
        };
        let id = make_id(&[
            &make_id(&[owner, name]),
            &decl_salt(&format!("typescript_{kind}:{name}")),
        ]);
        let label = if relation == "method" {
            format!(".{name}()")
        } else {
            format!("{name}()")
        };
        self.add_node(&id, &label, line);
        if let Some(slot) = self.node_mut(&id) {
            slot.callable = true;
            let mut metadata = serde_json::Map::new();
            metadata.insert(
                "kind".to_owned(),
                serde_json::Value::String("ts_scoped_callable".to_owned()),
            );
            slot.metadata = Some(metadata);
        }
        self.add_edge(owner, &id, relation, line, None);
        if let Some(body) = function.child_by_field_name("body") {
            self.bodies.push((id, body));
        }
    }
}
