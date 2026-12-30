// Ported from graphify/extractors/python_scope.py:7-38 and graphify/extractors/engine.py:4421-4514
// and graphify/extractors/engine.py:4796-4980

use std::collections::HashSet;

use tree_sitter::Node;

use crate::syntax::{
    child_of_kind, children, field_text, fields, named_children, text, walk_below,
};

pub type Names<'t> = HashSet<&'t str>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ComprehensionTargets {
    Include,
    Exclude,
}

pub fn is_scope(node: Node) -> bool {
    matches!(
        node.kind(),
        "function_definition" | "class_definition" | "lambda"
    )
}

pub fn is_import(node: Node) -> bool {
    matches!(node.kind(), "import_statement" | "import_from_statement")
}

pub fn parameter_name<'t>(parameter: Node<'t>) -> Option<Node<'t>> {
    match parameter.kind() {
        "identifier" => Some(parameter),
        "typed_parameter"
        | "default_parameter"
        | "typed_default_parameter"
        | "list_splat_pattern"
        | "dictionary_splat_pattern" => parameter
            .child_by_field_name("name")
            .or_else(|| child_of_kind(parameter, "identifier")),
        _ => None,
    }
}

pub fn parameter_names<'t>(function: Node<'t>, source: &'t str) -> Names<'t> {
    function
        .child_by_field_name("parameters")
        .map(children)
        .unwrap_or_default()
        .into_iter()
        .filter_map(parameter_name)
        .map(|name| text(name, source))
        .collect()
}

pub fn assignment_targets<'t>(target: Option<Node<'t>>, source: &'t str, names: &mut Names<'t>) {
    let mut pending: Vec<Node> = target.into_iter().collect();
    while let Some(node) = pending.pop() {
        match node.kind() {
            "identifier" => {
                names.insert(text(node, source));
            }
            "pattern_list" | "tuple_pattern" | "list_pattern" => pending.extend(children(node)),
            _ => {}
        }
    }
}

pub fn identifiers<'t>(root: Node<'t>, source: &'t str) -> Names<'t> {
    let mut names = Names::new();
    let mut pending = vec![root];
    while let Some(node) = pending.pop() {
        if node.kind() == "identifier" {
            names.insert(text(node, source));
        }
        pending.extend(children(node));
    }
    names
}

fn as_targets<'t>(clause: Node<'t>, source: &'t str, names: &mut Names<'t>) {
    let alias = clause.child_by_field_name("alias").or_else(|| {
        named_children(clause)
            .into_iter()
            .find(|child| child.kind() == "as_pattern")?
            .child_by_field_name("alias")
    });
    let mut pending: Vec<Node> = alias.into_iter().collect();
    while let Some(node) = pending.pop() {
        match node.kind() {
            "identifier" => {
                names.insert(text(node, source));
            }
            "as_pattern_target"
            | "tuple"
            | "list"
            | "list_splat"
            | "parenthesized_expression"
            | "pattern_list"
            | "tuple_pattern"
            | "list_pattern" => pending.extend(named_children(node)),
            _ => {}
        }
    }
}

pub fn case_captures<'t>(pattern: Node<'t>, source: &'t str, names: &mut Names<'t>) {
    let mut pending = vec![pattern];
    while let Some(node) = pending.pop() {
        let nested = named_children(node);
        match node.kind() {
            "dotted_name" => {
                if let [name] = nested.as_slice() {
                    names.insert(text(*name, source));
                }
            }
            "splat_pattern" | "as_pattern" => {
                for child in nested {
                    if child.kind() == "identifier" {
                        names.insert(text(child, source));
                    } else {
                        pending.push(child);
                    }
                }
            }
            "class_pattern" => {
                pending.extend(nested.into_iter().filter(|c| c.kind() != "dotted_name"));
            }
            "keyword_pattern" => pending.extend(nested.into_iter().skip(1)),
            "dict_pattern" => {
                pending.extend(fields(node, "value"));
                pending.extend(nested.into_iter().filter(|c| c.kind() == "splat_pattern"));
            }
            _ => pending.extend(nested),
        }
    }
}

/// Names that assignments, loops and `:=` below `root` bind, without entering nested scopes.
pub fn rebound_names<'t>(
    root: Node<'t>,
    source: &'t str,
    comprehensions: ComprehensionTargets,
) -> Names<'t> {
    let mut names = Names::new();
    walk_below(root, |node| {
        let field = match node.kind() {
            _ if is_scope(node) => return false,
            "assignment" | "for_statement" => "left",
            "for_in_clause" if comprehensions == ComprehensionTargets::Include => "left",
            "named_expression" => "name",
            _ => return true,
        };
        assignment_targets(node.child_by_field_name(field), source, &mut names);
        true
    });
    names
}

pub fn local_names<'t>(
    function: Node<'t>,
    source: &'t str,
    comprehensions: ComprehensionTargets,
) -> Names<'t> {
    let mut names = parameter_names(function, source);
    let Some(body) = function.child_by_field_name("body") else {
        return names;
    };
    walk_below(body, |node| {
        match node.kind() {
            _ if is_scope(node) => return false,
            "assignment" | "for_statement" => {
                assignment_targets(node.child_by_field_name("left"), source, &mut names);
            }
            "for_in_clause" if comprehensions == ComprehensionTargets::Include => {
                assignment_targets(node.child_by_field_name("left"), source, &mut names);
            }
            "named_expression" => {
                assignment_targets(node.child_by_field_name("name"), source, &mut names);
            }
            "with_item" | "except_clause" => as_targets(node, source, &mut names),
            "case_clause" => {
                for pattern in children(node) {
                    if pattern.kind() == "case_pattern" {
                        case_captures(pattern, source, &mut names);
                    }
                }
            }
            _ => {}
        }
        true
    });
    names
}

pub fn global_names<'t>(function: Node<'t>, source: &'t str) -> Names<'t> {
    let mut names = Names::new();
    if let Some(body) = function.child_by_field_name("body") {
        walk_below(body, |node| {
            if node.kind() == "global_statement" {
                names.extend(identifiers(node, source));
                return false;
            }
            !is_scope(node)
        });
    }
    names
}

pub fn import_bound_names<'t>(import: Node<'t>, source: &'t str) -> Vec<&'t str> {
    fields(import, "name")
        .into_iter()
        .map(|item| {
            field_text(item, "alias", source).unwrap_or_else(|| {
                let name = text(item, source);
                name.split('.').next().unwrap_or(name)
            })
        })
        .collect()
}

pub fn local_import_names<'t>(scope: Node<'t>, source: &'t str) -> Names<'t> {
    let mut names = Names::new();
    if let Some(body) = scope.child_by_field_name("body") {
        walk_below(body, |node| {
            if is_import(node) {
                names.extend(import_bound_names(node, source));
            }
            !is_scope(node)
        });
    }
    names
}

/// Names rebound by assignment at module scope. Function and class bodies are skipped.
pub fn module_bound_names<'t>(root: Node<'t>, source: &'t str) -> Names<'t> {
    rebound_names(root, source, ComprehensionTargets::Include)
}

/// Locals visible to `caller` from enclosing Python functions, excluding names the
/// nested scope itself claims. Matches `python_enclosing_locals` in the upstream extractor.
pub fn enclosing_locals<'t>(
    caller: &str,
    source: &'t str,
    function_node: impl Fn(&str) -> Option<Node<'t>>,
    scope_parents: &std::collections::HashMap<String, String>,
    lexical: &std::collections::HashMap<String, std::collections::HashMap<String, String>>,
    cache: &mut ScopeCache,
) -> HashSet<String> {
    let mut bound = HashSet::new();
    let mut claimed = cache.claims(caller, source, &function_node, lexical);
    let mut seen = HashSet::from([caller.to_owned()]);
    let mut scope = scope_parents.get(caller).cloned();
    while let Some(current) = scope {
        if !seen.insert(current.clone()) {
            break;
        }
        let visible = cache.visible(&current, source, &function_node);
        bound.extend(
            visible
                .iter()
                .filter(|name| !claimed.contains(*name))
                .cloned(),
        );
        claimed.extend(visible.iter().cloned());
        claimed.extend(cache.claims(&current, source, &function_node, lexical));
        scope = scope_parents.get(&current).cloned();
    }
    bound
}

#[derive(Default)]
pub struct ScopeCache {
    visible: std::collections::HashMap<String, HashSet<String>>,
    claims: std::collections::HashMap<String, HashSet<String>>,
}

impl ScopeCache {
    fn visible<'t>(
        &mut self,
        scope: &str,
        source: &'t str,
        function_node: &impl Fn(&str) -> Option<Node<'t>>,
    ) -> HashSet<String> {
        if let Some(names) = self.visible.get(scope) {
            return names.clone();
        }
        let names = visible_locals(scope, source, function_node);
        self.visible.insert(scope.to_owned(), names.clone());
        names
    }

    fn claims<'t>(
        &mut self,
        scope: &str,
        source: &'t str,
        function_node: &impl Fn(&str) -> Option<Node<'t>>,
        lexical: &std::collections::HashMap<String, std::collections::HashMap<String, String>>,
    ) -> HashSet<String> {
        if let Some(names) = self.claims.get(scope) {
            return names.clone();
        }
        let names = scope_claims(scope, source, function_node, lexical);
        self.claims.insert(scope.to_owned(), names.clone());
        names
    }
}

fn visible_locals<'t>(
    scope: &str,
    source: &'t str,
    function_node: impl Fn(&str) -> Option<Node<'t>>,
) -> HashSet<String> {
    let Some(function) = function_node(scope) else {
        return HashSet::new();
    };
    let mut names: HashSet<String> = local_names(function, source, ComprehensionTargets::Exclude)
        .into_iter()
        .map(str::to_owned)
        .collect();
    for name in global_names(function, source) {
        names.remove(name);
    }
    names
}

fn scope_claims<'t>(
    scope: &str,
    source: &'t str,
    function_node: impl Fn(&str) -> Option<Node<'t>>,
    lexical: &std::collections::HashMap<String, std::collections::HashMap<String, String>>,
) -> HashSet<String> {
    let mut names = HashSet::new();
    if let Some(children) = lexical.get(scope) {
        names.extend(children.keys().cloned());
    }
    if let Some(function) = function_node(scope) {
        names.extend(
            local_import_names(function, source)
                .into_iter()
                .map(str::to_owned),
        );
        names.extend(
            global_names(function, source)
                .into_iter()
                .map(str::to_owned),
        );
    }
    names
}
