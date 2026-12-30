use tree_sitter::{Language, Parser};

fn assert_parses(name: &str, language: Language, source: &str) {
    let mut parser = Parser::new();
    parser
        .set_language(&language)
        .unwrap_or_else(|error| panic!("{name}: {error}"));
    let tree = parser.parse(source, None).unwrap();
    let root = tree.root_node();
    assert!(root.child_count() > 0, "{name}: empty tree");
    assert!(!root.has_error(), "{name}: {}", root.to_sexp());
}

#[test]
fn rust() {
    assert_parses(
        "rust",
        tree_sitter_rust::LANGUAGE.into(),
        "fn main() { run(1); }\n",
    );
}

#[test]
fn python() {
    assert_parses(
        "python",
        tree_sitter_python::LANGUAGE.into(),
        "def f(x):\n    return x\n",
    );
}

#[test]
fn typescript() {
    let source = "interface A { x: number }\nconst f = (a: A): number => a.x;\n";
    assert_parses(
        "typescript",
        tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
        source,
    );
}

#[test]
fn tsx() {
    let source = "const App = () => <div className=\"a\">hi</div>;\n";
    assert_parses("tsx", tree_sitter_typescript::LANGUAGE_TSX.into(), source);
}

#[test]
fn swift() {
    let source = "struct A {\n    let x: Int\n    func f() -> Int { return x }\n}\n";
    assert_parses("swift", tree_sitter_swift::LANGUAGE.into(), source);
}
