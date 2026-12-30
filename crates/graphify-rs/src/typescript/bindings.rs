use std::collections::HashSet;

use tree_sitter::Node;

use crate::syntax::{named_children, text};

thread_local! {
    static BINDING_MEMO: std::cell::RefCell<std::collections::HashMap<(usize, usize), HashSet<String>>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

pub(super) fn clear_binding_memo() {
    BINDING_MEMO.with(|memo| memo.borrow_mut().clear());
    crate::typescript::shadow::clear_callable_memo();
}

pub(super) fn binds(scope: Node, name: &str, source: &str) -> bool {
    let key = (scope.start_byte(), scope.end_byte());
    if let Some(found) =
        BINDING_MEMO.with(|memo| memo.borrow().get(&key).map(|names| names.contains(name)))
    {
        return found;
    }
    let names = bound_names(scope, source);
    let found = names.contains(name);
    BINDING_MEMO.with(|memo| {
        memo.borrow_mut().insert(key, names);
    });
    found
}

fn bound_names(scope: Node, source: &str) -> HashSet<String> {
    let mut names = HashSet::new();
    if let Some(params) = scope.child_by_field_name("parameters") {
        for param in named_children(params) {
            let pattern = param.child_by_field_name("pattern").unwrap_or(param);
            collect_pattern(pattern, source, &mut names);
        }
    }
    if scope.kind() == "arrow_function"
        && let Some(param) = scope.child_by_field_name("parameter")
    {
        names.insert(text(param, source).to_owned());
    }
    let Some(body) = scope.child_by_field_name("body") else {
        return names;
    };
    crate::syntax::walk_below(body, |node| {
        if matches!(
            node.kind(),
            "function_declaration"
                | "generator_function_declaration"
                | "method_definition"
                | "arrow_function"
                | "function_expression"
                | "function"
                | "generator_function"
        ) {
            return false;
        }
        if node.kind() == "variable_declarator"
            && let Some(bound) = node.child_by_field_name("name")
        {
            collect_pattern(bound, source, &mut names);
            return false;
        }
        true
    });
    names
}

pub(super) fn pattern_binds(pattern: Node, name: &str, source: &str) -> bool {
    if pattern.kind() == "identifier" || pattern.kind() == "shorthand_property_identifier_pattern" {
        return text(pattern, source) == name;
    }
    let mut found = false;
    crate::syntax::walk_below(pattern, |node| {
        if matches!(
            node.kind(),
            "identifier" | "shorthand_property_identifier_pattern"
        ) && text(node, source) == name
        {
            found = true;
            return false;
        }
        true
    });
    found
}

fn collect_pattern(pattern: Node, source: &str, names: &mut HashSet<String>) {
    if pattern.kind() == "identifier" || pattern.kind() == "shorthand_property_identifier_pattern" {
        names.insert(text(pattern, source).to_owned());
        return;
    }
    crate::syntax::walk_below(pattern, |node| {
        if matches!(
            node.kind(),
            "identifier" | "shorthand_property_identifier_pattern"
        ) {
            names.insert(text(node, source).to_owned());
            return false;
        }
        true
    });
}
