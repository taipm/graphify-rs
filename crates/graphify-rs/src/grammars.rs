use tree_sitter::Language;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grammar {
    Rust,
    Python,
    TypeScript,
    Tsx,
    Swift,
    Blood,
}

impl From<Grammar> for Language {
    fn from(grammar: Grammar) -> Self {
        match grammar {
            Grammar::Rust => tree_sitter_rust::LANGUAGE.into(),
            Grammar::Python => tree_sitter_python::LANGUAGE.into(),
            Grammar::TypeScript => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
            Grammar::Tsx => tree_sitter_typescript::LANGUAGE_TSX.into(),
            Grammar::Swift => tree_sitter_swift::LANGUAGE.into(),
            Grammar::Blood => tree_sitter_blood::LANGUAGE.into(),
        }
    }
}
