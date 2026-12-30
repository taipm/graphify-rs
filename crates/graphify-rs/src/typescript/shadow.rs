use std::cell::RefCell;
use std::collections::HashMap;

use tree_sitter::Node;

use crate::syntax::text;

type CallableMemo = HashMap<(usize, usize, usize), HashMap<String, ()>>;

thread_local! {
    static CALLABLE: RefCell<CallableMemo> = RefCell::new(HashMap::new());
}

pub(super) fn clear_callable_memo() {
    CALLABLE.with(|memo| memo.borrow_mut().clear());
}

pub(super) fn call_shadowed(node: Node, name: &str, source: &str) -> bool {
    let mut current = node.parent();
    while let Some(scope) = current {
        if function_scope(scope) && crate::typescript::bindings::binds(scope, name, source) {
            return !local_callable(scope, name, source);
        }
        if scope.kind() == "for_in_statement"
            && scope
                .child_by_field_name("left")
                .is_some_and(|left| crate::typescript::bindings::pattern_binds(left, name, source))
        {
            return true;
        }
        if scope.kind() == "catch_clause"
            && scope.child_by_field_name("parameter").is_some_and(|param| {
                crate::typescript::bindings::pattern_binds(param, name, source)
            })
        {
            return true;
        }
        current = scope.parent();
    }
    false
}

pub(super) fn shadowed(node: Node, name: &str, source: &str) -> bool {
    let mut current = node.parent();
    while let Some(scope) = current {
        if function_scope(scope) && crate::typescript::bindings::binds(scope, name, source) {
            return true;
        }
        if scope.kind() == "for_in_statement"
            && scope
                .child_by_field_name("left")
                .is_some_and(|left| crate::typescript::bindings::pattern_binds(left, name, source))
        {
            return true;
        }
        if scope.kind() == "catch_clause"
            && scope.child_by_field_name("parameter").is_some_and(|param| {
                crate::typescript::bindings::pattern_binds(param, name, source)
            })
        {
            return true;
        }
        current = scope.parent();
    }
    false
}

fn local_callable(scope: Node, name: &str, source: &str) -> bool {
    let key = (
        source.as_ptr() as usize,
        scope.start_byte(),
        scope.end_byte(),
    );
    if let Some(found) = CALLABLE.with(|memo| {
        memo.borrow()
            .get(&key)
            .map(|names| names.contains_key(name))
    }) {
        return found;
    }
    let names = callable_names(scope, source);
    let found = names.contains_key(name);
    CALLABLE.with(|memo| {
        memo.borrow_mut().insert(key, names);
    });
    found
}

fn callable_names(scope: Node, source: &str) -> HashMap<String, ()> {
    let mut names = HashMap::new();
    let Some(body) = scope.child_by_field_name("body") else {
        return names;
    };
    crate::syntax::walk_below(body, |node| {
        if function_scope(node) {
            return false;
        }
        if node.kind() == "variable_declarator"
            && let Some(bound) = node.child_by_field_name("name")
            && bound.kind() == "identifier"
            && node
                .child_by_field_name("value")
                .map(unwrap_value)
                .is_some_and(|value| {
                    matches!(
                        value.kind(),
                        "arrow_function"
                            | "function_expression"
                            | "function"
                            | "generator_function"
                    )
                })
        {
            names.insert(text(bound, source).to_owned(), ());
            return false;
        }
        true
    });
    names
}

fn function_scope(node: Node) -> bool {
    matches!(
        node.kind(),
        "function_declaration"
            | "generator_function_declaration"
            | "method_definition"
            | "arrow_function"
            | "function_expression"
            | "function"
            | "generator_function"
    )
}

fn unwrap_value(mut node: Node<'_>) -> Node<'_> {
    while matches!(node.kind(), "as_expression" | "satisfies_expression") {
        let Some(inner) = crate::syntax::named_children(node).into_iter().next() else {
            break;
        };
        node = inner;
    }
    node
}
