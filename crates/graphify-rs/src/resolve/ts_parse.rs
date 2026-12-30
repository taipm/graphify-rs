// Ported from graphify/extractors/resolution.py:2435-2525 and graphify/extractors/resolution.py:2614-2658

use std::cell::RefCell;
use std::collections::HashMap;

use tree_sitter::Parser;

thread_local! {
    static TREES: RefCell<HashMap<String, (usize, tree_sitter::Tree)>> = RefCell::new(HashMap::new());
    static SOURCES: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
}

pub(crate) fn clear_parse_cache() {
    TREES.with(|cache| cache.borrow_mut().clear());
    SOURCES.with(|cache| cache.borrow_mut().clear());
}

pub(super) fn read_source(root: &std::path::Path, path: &str) -> Option<String> {
    if let Some(source) = SOURCES.with(|cache| cache.borrow().get(path).cloned()) {
        return Some(source);
    }
    let source = std::fs::read_to_string(root.join(path)).ok()?;
    SOURCES.with(|cache| {
        cache.borrow_mut().insert(path.to_owned(), source.clone());
    });
    Some(source)
}

pub(super) fn parse(path: &str, source: &str) -> Option<tree_sitter::Tree> {
    if let Some(tree) = TREES.with(|cache| {
        cache
            .borrow()
            .get(path)
            .filter(|(len, _)| *len == source.len())
            .map(|(_, tree)| tree.clone())
    }) {
        return Some(tree);
    }
    let mut parser = Parser::new();
    let grammar = if path.ends_with(".tsx")
        || path.ends_with(".jsx")
        || path.ends_with(".js")
        || path.ends_with(".mjs")
        || path.ends_with(".cjs")
    {
        crate::grammars::Grammar::Tsx
    } else {
        crate::grammars::Grammar::TypeScript
    };
    parser.set_language(&grammar.into()).ok()?;
    let tree = parser.parse(source, None)?;
    TREES.with(|cache| {
        cache
            .borrow_mut()
            .insert(path.to_owned(), (source.len(), tree.clone()));
    });
    Some(tree)
}

pub(super) fn default_export_name(path: &str, source: &str) -> Option<String> {
    let tree = parse(path, source)?;
    let root = tree.root_node();
    let mut cursor = root.walk();
    for child in root.children(&mut cursor) {
        if child.kind() != "export_statement" {
            continue;
        }
        let mut inner = child.walk();
        if !child
            .children(&mut inner)
            .any(|node| node.kind() == "default")
        {
            continue;
        }
        if let Some(declaration) = child.child_by_field_name("declaration")
            && let Some(name) = declaration.child_by_field_name("name")
        {
            return Some(crate::syntax::text(name, source).to_owned());
        }
        if let Some(value) = child.child_by_field_name("value")
            && value.kind() == "identifier"
        {
            return Some(crate::syntax::text(value, source).to_owned());
        }
    }
    None
}

pub(super) fn default_local(node: tree_sitter::Node, source: &str) -> Option<String> {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() != "import_clause" {
            continue;
        }
        let mut inner = child.walk();
        for sub in child.children(&mut inner) {
            if sub.kind() == "identifier" {
                return Some(crate::syntax::text(sub, source).to_owned());
            }
        }
    }
    None
}

pub(super) fn named_pairs(
    node: tree_sitter::Node,
    source: &str,
    kind: &str,
) -> Vec<(String, String)> {
    let mut pairs = Vec::new();
    collect_specs(node, source, kind, &mut pairs);
    pairs
}

pub(super) fn collect_specs(
    node: tree_sitter::Node,
    source: &str,
    kind: &str,
    pairs: &mut Vec<(String, String)>,
) {
    if node.kind() == kind
        && let Some(name) = node.child_by_field_name("name")
    {
        let imported = crate::syntax::text(name, source).to_owned();
        let local = node
            .child_by_field_name("alias")
            .map(|alias| crate::syntax::text(alias, source).to_owned())
            .unwrap_or_else(|| imported.clone());
        pairs.push((imported, local));
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        collect_specs(child, source, kind, pairs);
    }
}

pub(super) fn module_of(node: tree_sitter::Node, source: &str) -> Option<String> {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "string" {
            return Some(
                crate::syntax::text(child, source)
                    .trim_matches(|c| c == '\'' || c == '"' || c == '`')
                    .to_owned(),
            );
        }
    }
    None
}

pub(super) fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}
