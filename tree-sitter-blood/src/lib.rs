//! Blood grammar from the PyPI `tree-sitter-blood` 0.1.4 sdist
//! (Graphify-Labs fork, MIT). crates.io `tree-sitter-blood` 0.0.2 and
//! `fcg-tree-sitter-blood` 0.1.0 are different grammars.

use tree_sitter_language::LanguageFn;

unsafe extern "C" {
    fn tree_sitter_blood() -> *const ();
}

/// tree-sitter language function for Blood (ABI 15).
pub const LANGUAGE: LanguageFn = unsafe { LanguageFn::from_raw(tree_sitter_blood) };
