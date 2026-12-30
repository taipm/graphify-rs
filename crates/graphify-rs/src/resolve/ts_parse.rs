// Ported from graphify/extractors/resolution.py:2435-2525 and graphify/extractors/resolution.py:2614-2658

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

use tree_sitter::Parser;

static GENERATION: AtomicU64 = AtomicU64::new(1);

thread_local! {
    static CURRENT: std::cell::Cell<u64> = const { std::cell::Cell::new(1) };
}

pub(crate) fn begin_extract() -> u64 {
    let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    enter(generation);
    generation
}

pub(crate) fn enter(generation: u64) {
    CURRENT.with(|current| current.set(generation));
}

pub(crate) fn generation() -> u64 {
    CURRENT.with(std::cell::Cell::get)
}

struct ParseCache {
    trees: HashMap<(u64, String), (usize, tree_sitter::Tree)>,
    sources: HashMap<(u64, String), String>,
}

static CACHE: LazyLock<Mutex<ParseCache>> = LazyLock::new(|| {
    Mutex::new(ParseCache {
        trees: HashMap::new(),
        sources: HashMap::new(),
    })
});

fn cache() -> MutexGuard<'static, ParseCache> {
    match CACHE.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

pub(crate) fn clear_parse_cache() {
    begin_extract();
    let current = generation();
    let mut cache = cache();
    cache
        .trees
        .retain(|(generation, _), _| *generation == current);
    cache
        .sources
        .retain(|(generation, _), _| *generation == current);
}

pub(super) fn read_source(root: &std::path::Path, path: &str) -> Option<String> {
    let key = (generation(), path.to_owned());
    if let Some(source) = cache().sources.get(&key).cloned() {
        return Some(source);
    }
    let source = std::fs::read_to_string(root.join(path)).ok()?;
    cache().sources.insert(key, source.clone());
    Some(source)
}

pub(super) fn parse(path: &str, source: &str) -> Option<tree_sitter::Tree> {
    let key = (generation(), path.to_owned());
    if let Some(tree) = cache()
        .trees
        .get(&key)
        .filter(|(len, _)| *len == source.len())
        .map(|(_, tree)| tree.clone())
    {
        return Some(tree);
    }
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
    let mut parser = Parser::new();
    parser.set_language(&grammar.into()).ok()?;
    let tree = parser.parse(source, None)?;
    cache().trees.insert(key, (source.len(), tree.clone()));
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
