// Ported from graphify/extractors/rust.py:299-329

use tree_sitter::Node;

use crate::rust::syntax::{children, line, text};

#[derive(Debug, Clone, Copy)]
pub struct ArgumentCall<'t> {
    pub callee: &'t str,
    pub line: usize,
}

pub fn argument_calls<'t>(token_tree: Node<'t>, source: &'t str) -> Vec<ArgumentCall<'t>> {
    let mut found = Vec::new();
    let mut stack = vec![token_tree];
    while let Some(tree) = stack.pop() {
        let tokens = children(tree);
        for (index, token) in tokens.iter().enumerate() {
            if token.kind() == "token_tree" {
                stack.push(*token);
                continue;
            }
            let called = tokens.get(index + 1).is_some_and(is_argument_list);
            let qualified = index
                .checked_sub(1)
                .and_then(|previous| tokens.get(previous))
                .is_some_and(|token| matches!(token.kind(), "." | "::" | "fn" | "$" | "#"));
            if token.kind() == "identifier" && called && !qualified {
                found.push(ArgumentCall {
                    callee: text(*token, source),
                    line: line(*token),
                });
            }
        }
    }
    found.sort_by_key(|call| call.line);
    found
}

fn is_argument_list(token: &Node) -> bool {
    token.kind() == "token_tree" && token.child(0).is_some_and(|open| open.kind() == "(")
}
