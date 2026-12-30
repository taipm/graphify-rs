// Ported from graphify/extractors/engine.py:8440-8470 and graphify/extractors/engine.py:9048-9065

use std::collections::HashMap;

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
        let mut planned = Vec::new();
        if named {
            self.direct_callables(body, owner, &mut planned);
        }
        for child in children(body) {
            if let Some((_, function, id)) =
                planned.iter().find(|(node, _, _)| node.id() == child.id())
            {
                let function = *function;
                let id = id.clone();
                if let Some(inner) = function.child_by_field_name("body") {
                    self.nested_named(inner, &id, true);
                    self.bodies.push((id.clone(), inner));
                    self.member_assignments(inner, &id, true);
                }
                continue;
            }
            self.nested_walk(child, owner, &planned);
        }
    }

    fn direct_callables(
        &mut self,
        body: Node<'t>,
        owner: &str,
        planned: &mut Vec<(Node<'t>, Node<'t>, String)>,
    ) {
        if body.kind() == "statement_block" {
            for statement in crate::syntax::named_children(body) {
                if statement.kind() != "lexical_declaration"
                    || !statement
                        .child(0)
                        .is_some_and(|child| child.kind() == "const")
                {
                    continue;
                }
                for child in children(statement) {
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
                        let name = text(name_node, self.source);
                        let id = self.scoped_callable(child, owner, name);
                        planned.push((statement, value, id));
                    }
                }
            }
        }
        self.returned_methods(body, owner, planned);
    }

    fn returned_methods(
        &mut self,
        body: Node<'t>,
        owner: &str,
        planned: &mut Vec<(Node<'t>, Node<'t>, String)>,
    ) {
        let Some(object) = returned_object(body) else {
            return;
        };
        let mut counts: HashMap<String, usize> = HashMap::new();
        let mut members = Vec::new();
        for member in crate::syntax::named_children(object) {
            let parsed = if member.kind() == "method_definition" {
                if children(member)
                    .into_iter()
                    .any(|child| matches!(child.kind(), "get" | "set"))
                {
                    None
                } else {
                    member
                        .child_by_field_name("name")
                        .filter(|name| name.kind() == "property_identifier")
                        .map(|name| (text(name, self.source).to_owned(), member))
                }
            } else if member.kind() == "pair" {
                let function = member.child_by_field_name("value");
                function
                    .filter(|value| FUNCTION_VALUES.contains(&value.kind()))
                    .and_then(|_| member.child_by_field_name("key"))
                    .filter(|key| key.kind() == "property_identifier")
                    .map(|key| {
                        (
                            text(key, self.source).to_owned(),
                            function.unwrap_or(member),
                        )
                    })
            } else {
                None
            };
            if let Some((name, function)) = parsed {
                *counts.entry(name.clone()).or_default() += 1;
                members.push((name, function));
            }
        }
        for (name, function) in members {
            if counts.get(&name) != Some(&1) || normalize_id(&name).is_empty() {
                continue;
            }
            let id = self.returned_method(function, owner, &name);
            planned.push((function, function, id));
        }
    }

    fn returned_method(&mut self, function: Node<'t>, owner: &str, name: &str) -> String {
        let line = line(function);
        let base = make_id(&[owner, name]);
        let id = make_id(&[
            &base,
            &crate::ids::decl_salt(&format!("typescript_returned:{name}")),
        ]);
        self.add_node(&id, &format!(".{name}()"), line, true, false);
        if let Some(slot) = self.node_mut(&id) {
            let mut metadata = serde_json::Map::new();
            metadata.insert(
                "kind".to_owned(),
                serde_json::Value::String("ts_scoped_callable".to_owned()),
            );
            slot.metadata = Some(metadata);
        }
        self.add_edge(owner, &id, "method", line, None);
        self.methods
            .entry((owner.to_owned(), name.to_owned()))
            .or_insert(id.clone());
        id
    }

    fn nested_walk(
        &mut self,
        node: Node<'t>,
        owner: &str,
        planned: &[(Node<'t>, Node<'t>, String)],
    ) {
        if let Some((_, function, id)) = planned.iter().find(|(item, _, _)| item.id() == node.id())
        {
            let function = *function;
            let id = id.clone();
            if let Some(body) = function.child_by_field_name("body") {
                self.nested_named(body, &id, true);
                if !self.bodies.iter().any(|(_, owned)| owned.id() == body.id()) {
                    self.bodies.push((id.clone(), body));
                }
                self.member_assignments(body, &id, true);
            }
            return;
        }
        if FUNCTION_TYPES.contains(&node.kind()) {
            if let Some(name) = field_text(node, "name", self.source) {
                self.nested_function(node, owner, name);
            }
            return;
        }
        if FUNCTION_VALUES.contains(&node.kind()) {
            if let Some(body) = node.child_by_field_name("body") {
                self.nested_named(body, owner, false);
            }
            return;
        }
        for child in children(node) {
            self.nested_walk(child, owner, planned);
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
            self.bodies.push((id.clone(), body));
            self.member_assignments(body, &id, true);
        }
    }

    fn scoped_callable(&mut self, node: Node<'t>, owner: &str, name: &str) -> String {
        if normalize_id(name).is_empty() {
            return String::new();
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
        id
    }
}

fn returned_object(body: Node) -> Option<Node> {
    let mut returned = Vec::new();
    if body.kind() == "statement_block" {
        for statement in crate::syntax::named_children(body) {
            if statement.kind() == "return_statement" {
                returned.extend(
                    crate::syntax::named_children(statement)
                        .into_iter()
                        .filter(|child| !child.is_extra()),
                );
            }
        }
    } else {
        returned.push(body);
    }
    let [object] = returned.as_slice() else {
        return None;
    };
    let mut object = *object;
    while object.kind() == "parenthesized_expression" {
        let inner: Vec<Node> = crate::syntax::named_children(object)
            .into_iter()
            .filter(|child| !child.is_extra())
            .collect();
        let [only] = inner.as_slice() else {
            return None;
        };
        object = *only;
    }
    (object.kind() == "object").then_some(object)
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
