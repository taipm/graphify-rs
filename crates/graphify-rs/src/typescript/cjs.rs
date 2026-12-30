// Ported from graphify/extractors/engine.py:8841-8946 and graphify/extractors/engine.py:9103-9145

use tree_sitter::Node;

use crate::ids::{DeclKind, make_id, normalize_id};
use crate::syntax::{children, line, text};
use crate::typescript::Extractor;

const FUNCTION_VALUES: [&str; 4] = [
    "arrow_function",
    "function_expression",
    "function",
    "generator_function",
];

impl<'t> Extractor<'t> {
    pub(super) fn commonjs_export(&mut self, node: Node<'t>) {
        let Some(assign) = children(node)
            .into_iter()
            .find(|child| child.kind() == "assignment_expression")
        else {
            return;
        };
        let Some(left) = assign.child_by_field_name("left") else {
            return;
        };
        let Some(value) = assign.child_by_field_name("right") else {
            return;
        };
        if !FUNCTION_VALUES.contains(&value.kind()) {
            return;
        }
        let written = text(left, self.source);
        let name = if written == "module.exports" || written == "exports" {
            "default"
        } else if let Some(rest) = written.strip_prefix("module.exports.") {
            rest
        } else if let Some(rest) = written.strip_prefix("exports.") {
            rest
        } else {
            return;
        };
        if name.is_empty() || normalize_id(name).is_empty() {
            return;
        }
        let line = line(node);
        let id = self.declare(&make_id(&[&self.stem, name]), name, DeclKind::Fn);
        self.add_node(&id, &format!("{name}()"), line, true, false);
        self.add_edge(&self.file_id.clone(), &id, "contains", line, None);
        self.free.insert(name.to_owned(), id.clone());
        if let Some(body) = value.child_by_field_name("body") {
            self.nested(body, &id);
            self.bodies.push((id, body));
        }
    }

    pub(super) fn destructured(&mut self, declarator: Node<'t>, pattern: Node<'t>) {
        let module_level = declarator.parent().is_some_and(|parent| {
            parent
                .parent()
                .is_some_and(|scope| scope.kind() == "program")
                || parent.kind() == "program"
                || parent
                    .parent()
                    .is_some_and(|scope| scope.kind() == "export_statement")
        });
        let exported = declarator.parent().is_some_and(|parent| {
            parent
                .parent()
                .is_some_and(|scope| scope.kind() == "export_statement")
        });
        if !module_level || !exported {
            return;
        }
        let line = line(declarator);
        if exported {
            for prop in crate::syntax::named_children(pattern) {
                let name = if prop.kind() == "shorthand_property_identifier_pattern" {
                    text(prop, self.source)
                } else if prop.kind() == "pair_pattern" {
                    prop.child_by_field_name("key")
                        .map(|key| text(key, self.source))
                        .unwrap_or("")
                } else {
                    ""
                };
                if name.is_empty() || normalize_id(name).is_empty() {
                    continue;
                }
                let id = self.declare(&make_id(&[&self.stem, name]), name, DeclKind::Var);
                self.add_node(&id, name, line, false, false);
                self.add_edge(&self.file_id.clone(), &id, "contains", line, None);
                self.free.insert(name.to_owned(), id);
            }
            return;
        }
        let label = text(pattern, self.source);
        let names: Vec<&str> = crate::syntax::named_children(pattern)
            .into_iter()
            .filter(|prop| prop.kind() == "shorthand_property_identifier_pattern")
            .map(|prop| text(prop, self.source))
            .collect();
        let key = if let [name] = names.as_slice() {
            (*name).to_owned()
        } else {
            crate::ids::normalize_id(label)
        };
        if key.is_empty() {
            return;
        }
        let id = make_id(&[&self.stem, &key]);
        self.add_node(&id, label, line, false, false);
        self.add_edge(&self.file_id.clone(), &id, "contains", line, None);
    }
}
