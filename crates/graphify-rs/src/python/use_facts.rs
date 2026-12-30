// Ported from graphify/extractors/resolution.py:4870-5071

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use tree_sitter::Node;

use crate::syntax::{children, text};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PythonUseFacts {
    pub imports: Vec<UseImport>,
    pub defs: Vec<UseDef>,
    pub names: Vec<UseName>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UseImport {
    pub module: String,
    pub imported: String,
    pub local: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UseDef {
    pub name: String,
    pub line: String,
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UseName {
    pub name: String,
    pub start: usize,
    pub line: usize,
}

fn store() -> &'static Mutex<HashMap<String, PythonUseFacts>> {
    static FACTS: OnceLock<Mutex<HashMap<String, PythonUseFacts>>> = OnceLock::new();
    FACTS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn remember(path: &str, facts: PythonUseFacts) {
    if let Ok(mut facts_by_path) = store().lock() {
        facts_by_path.insert(path.to_owned(), facts);
    }
}

pub fn clear() {
    if let Ok(mut facts) = store().lock() {
        facts.clear();
    }
}

pub fn take_all() -> HashMap<String, PythonUseFacts> {
    store()
        .lock()
        .map(|mut facts| std::mem::take(&mut *facts))
        .unwrap_or_default()
}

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
