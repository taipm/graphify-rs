use std::collections::HashSet;

use graphify_rs::ids::{
    DeclIdRegistry, DeclKind, decl_salt, file_stem, make_id, normalize_id, strip_diacritics_lower,
};
use serde_json::Value;

fn golden(section: &str) -> Vec<Value> {
    let fixture: Value = serde_json::from_str(include_str!("fixtures/ids.json")).unwrap();
    fixture[section].as_array().unwrap().clone()
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap()
}

fn kind(value: &Value) -> DeclKind {
    match text(value) {
        "type" => DeclKind::Type,
        "fn" => DeclKind::Fn,
        "var" => DeclKind::Var,
        "ns" => DeclKind::Ns,
        "alias" => DeclKind::Alias,
        other => panic!("unknown kind {other}"),
    }
}

#[test]
fn normalize_id_matches_python_and_is_a_fixpoint() {
    for case in golden("normalize_id") {
        let (input, expected) = (text(&case[0]), text(&case[1]));
        assert_eq!(normalize_id(input), expected, "{input:?}");
        assert_eq!(
            normalize_id(expected),
            expected,
            "{input:?} is not a fixpoint"
        );
    }
    assert_eq!(normalize_id("İslemYap"), "i_slemyap");
}

#[test]
fn make_id_matches_python() {
    for case in golden("make_id") {
        let parts: Vec<&str> = case[0].as_array().unwrap().iter().map(text).collect();
        assert_eq!(make_id(&parts), text(&case[1]), "{parts:?}");
    }
}

#[test]
fn decl_salt_matches_python() {
    for case in golden("decl_salt") {
        assert_eq!(decl_salt(text(&case[0])), text(&case[1]));
    }
}

#[test]
fn file_stem_keeps_every_path_segment() {
    for (path, stem) in [
        (
            "crates/daemon/src/turn/profile.rs",
            "crates/daemon/src/turn/profile",
        ),
        ("setup.py", "setup"),
        ("a.b/c", "a.b/c"),
        ("a/b.test.py", "a/b.test"),
        ("a/.hidden", "a/.hidden"),
        ("", ""),
    ] {
        assert_eq!(file_stem(path), stem);
    }
}

#[test]
fn strip_diacritics_lower_folds_labels() {
    assert_eq!(strip_diacritics_lower("Đường Dẫn"), "đuong dan");
    assert_eq!(strip_diacritics_lower("Café.RS"), "cafe.rs");
    assert_eq!(strip_diacritics_lower("ﬁle"), "file");
}

#[test]
fn registry_replays_python_sequences() {
    for (sequence, operations) in golden("registry").iter().enumerate() {
        let mut registry = DeclIdRegistry::new(&["m", "m_bar"]);
        let mut taken = HashSet::from(["m".to_owned(), "m_bar".to_owned()]);
        for operation in operations.as_array().unwrap() {
            let context = format!("sequence {sequence}: {operation}");
            if operation[0] == "resolve" {
                let id = registry.resolve(
                    text(&operation[1]),
                    text(&operation[2]),
                    kind(&operation[3]),
                    &taken,
                );
                assert_eq!(id, text(&operation[5]), "{context}");
                if operation[4] == true {
                    taken.insert(id);
                }
            } else {
                let kinds: Vec<DeclKind> =
                    operation[2].as_array().unwrap().iter().map(kind).collect();
                let found = registry.lookup(text(&operation[1]), &kinds);
                assert_eq!(found, operation[3].as_str(), "{context}");
            }
        }
    }
}

#[test]
fn registry_salts_only_distinct_declarations() {
    let mut registry = DeclIdRegistry::new(&[]);
    let mut taken = HashSet::new();
    let mut declare = |name: &str, kind| {
        let id = registry.resolve("foo", name, kind, &taken);
        taken.insert(id.clone());
        id
    };
    assert_eq!(declare("Foo", DeclKind::Type), "foo");
    assert_eq!(declare("Foo", DeclKind::Type), "foo");
    assert_eq!(declare("FOO", DeclKind::Type), "foo");
    assert_eq!(
        declare("foo", DeclKind::Fn),
        format!("foo_{}", decl_salt("foo"))
    );
    assert_eq!(
        declare("_Foo", DeclKind::Type),
        format!("foo_{}", decl_salt("_Foo"))
    );
    assert_eq!(registry.lookup("Foo", &DeclKind::ALL), Some("foo"));
}
