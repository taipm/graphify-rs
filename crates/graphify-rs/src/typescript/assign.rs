// Ported from graphify/extractors/engine.py:8623-8760

use tree_sitter::Node;

use crate::ids::{make_id, normalize_id};
use crate::syntax::{children, line, text};
use crate::typescript::Extractor;

const FUNCTION_VALUES: [&str; 4] = [
    "arrow_function",
    "function_expression",
    "function",
    "generator_function",
];

impl<'t> Extractor<'t> {
    pub(super) fn member_assignments(&mut self, body: Node<'t>, owner: &str, as_method: bool) {
        for statement in children(body) {
            if statement.kind() != "expression_statement" {
                continue;
            }
            let Some(assign) = children(statement)
                .into_iter()
                .find(|child| child.kind() == "assignment_expression")
            else {
                continue;
            };
            let Some(value) = assign.child_by_field_name("right") else {
                continue;
            };
            if !FUNCTION_VALUES.contains(&value.kind()) {
                continue;
            }
            let Some(left) = assign.child_by_field_name("left") else {
                continue;
            };
            let Some(name) = this_member(left, self.source) else {
                continue;
            };
            if normalize_id(name).is_empty() {
                continue;
            }
            let line = line(assign);
            let id = make_id(&[owner, name]);
            let label = if as_method {
                format!(".{name}()")
            } else {
                format!("{name}()")
            };
            self.add_node(&id, &label, line, true, false);
            self.add_edge(
                owner,
                &id,
                if as_method { "method" } else { "contains" },
                line,
                None,
            );
            self.methods
                .entry((owner.to_owned(), name.to_owned()))
                .or_insert(id.clone());
            if let Some(inner) = value.child_by_field_name("body") {
                self.nested(inner, &id);
                self.bodies.push((id, inner));
            }
        }
    }
}

fn this_member<'a>(left: Node<'a>, source: &'a str) -> Option<&'a str> {
    if left.kind() != "member_expression" {
        return None;
    }
    let object = left.child_by_field_name("object")?;
    if object.kind() != "this" {
        return None;
    }
    let property = left.child_by_field_name("property")?;
    Some(text(property, source))
}
