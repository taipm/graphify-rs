// Ported from graphify/extractors/resolution.py:4870-5071

use tree_sitter::Node;

use crate::schema::{PythonUseFacts, UseDef, UseImport, UseName};
use crate::syntax::{children, text};

// children is still used for import bindings

pub fn collect(path: &str, root: Node, source: &str) -> PythonUseFacts {
    let mut facts = PythonUseFacts::default();
    walk(root, source, false, &mut facts, None);
    let locals: std::collections::HashSet<&str> = facts
        .imports
        .iter()
        .map(|import| import.local.as_str())
        .collect();
    facts
        .names
        .retain(|name| locals.contains(name.name.as_str()));
    let _ = path;
    facts
}

fn walk(
    node: Node,
    source: &str,
    in_import: bool,
    facts: &mut PythonUseFacts,
    locals: Option<&std::collections::HashSet<String>>,
) {
    let in_import =
        in_import || matches!(node.kind(), "import_statement" | "import_from_statement");
    if matches!(node.kind(), "function_definition" | "class_definition")
        && let Some(name) = node.child_by_field_name("name")
    {
        facts.defs.push(UseDef {
            name: text(name, source).to_owned(),
            line: format!("L{}", name.start_position().row + 1),
            start: node.start_byte(),
            end: node.end_byte(),
        });
    }
    if node.kind() == "import_from_statement"
        && let Some(module) = node.child_by_field_name("module_name")
    {
        let raw = text(module, source).to_owned();
        for child in children(node) {
            let (imported, local) = match child.kind() {
                "dotted_name" | "identifier" => {
                    let name = text(child, source);
                    (name, name)
                }
                "aliased_import" => {
                    let imported = child
                        .child_by_field_name("name")
                        .map(|name| text(name, source))
                        .unwrap_or("");
                    let local = child
                        .child_by_field_name("alias")
                        .map(|alias| text(alias, source))
                        .unwrap_or(imported);
                    (imported, local)
                }
                _ => continue,
            };
            if imported.is_empty() {
                continue;
            }
            facts.imports.push(UseImport {
                module: raw.clone(),
                imported: imported.to_owned(),
                local: local.to_owned(),
            });
        }
    }
    if node.kind() == "identifier" && !in_import {
        let name = text(node, source);
        if locals.is_none_or(|locals| locals.contains(name)) {
            facts.names.push(UseName {
                name: name.to_owned(),
                start: node.start_byte(),
                line: node.start_position().row + 1,
            });
        }
    }
    let mut cursor = node.walk();
    if cursor.goto_first_child() {
        loop {
            walk(cursor.node(), source, in_import, facts, locals);
            if !cursor.goto_next_sibling() {
                break;
            }
        }
    }
}
