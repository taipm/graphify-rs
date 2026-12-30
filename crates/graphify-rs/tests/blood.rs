use std::path::{Path, PathBuf};
use std::{env, fs, process};

use graphify_rs::discover::discover;
use graphify_rs::{Extracted, extract_graph};
use serde_json::Value;

struct Corpus(PathBuf);

impl Corpus {
    fn fixture() -> Self {
        let root = env::temp_dir().join(format!("graphify-rs-blood-{}", process::id()));
        fs::create_dir_all(&root).unwrap();
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/blood");
        copy_tree(&fixture, &root);
        Self(root)
    }

    fn extract(&self) -> Extracted {
        extract_graph(&self.0, &discover(&self.0).files)
    }
}

impl Drop for Corpus {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else if entry.path().extension().and_then(|ext| ext.to_str()) != Some("json") {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn golden() -> Value {
    serde_json::from_str(include_str!("fixtures/blood/graph.golden.json")).unwrap()
}

fn strip(items: &Value, links: bool) -> Vec<Value> {
    let mut rows: Vec<Value> = items
        .as_array()
        .unwrap()
        .iter()
        .cloned()
        .map(|mut item| {
            item.as_object_mut().unwrap().remove("community");
            item
        })
        .collect();
    if links {
        rows.sort_by(|left, right| {
            (
                left["source"].as_str(),
                left["target"].as_str(),
                left["relation"].as_str(),
            )
                .cmp(&(
                    right["source"].as_str(),
                    right["target"].as_str(),
                    right["relation"].as_str(),
                ))
        });
    } else {
        rows.sort_by(|left, right| left["id"].as_str().cmp(&right["id"].as_str()));
    }
    rows
}

#[test]
fn fixture_graph_matches_upstream_cli() {
    let extracted = Corpus::fixture().extract();
    assert_eq!(extracted.warnings, Vec::<String>::new());
    let graph = serde_json::to_value(extracted.graph).unwrap();
    let golden = golden();
    assert_eq!(
        strip(&graph["nodes"], false),
        strip(&golden["nodes"], false)
    );
    assert_eq!(strip(&graph["links"], true), strip(&golden["links"], true));
    assert_eq!(graph["graph"], golden["graph"]);
    assert_eq!(graph["directed"], golden["directed"]);
    assert_eq!(graph["multigraph"], golden["multigraph"]);
}

#[test]
fn migration_file_that_fails_to_parse_matches_upstream() {
    let root = env::temp_dir().join(format!("graphify-rs-blood-mig-{}", process::id()));
    fs::create_dir_all(&root).unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/blood_migration");
    copy_tree(&fixture, &root);
    let extracted = extract_graph(&root, &discover(&root).files);
    let graph = serde_json::to_value(extracted.graph).unwrap();
    let golden: Value =
        serde_json::from_str(include_str!("fixtures/blood_migration/graph.golden.json")).unwrap();
    let golden_ids: std::collections::BTreeSet<&str> = golden["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|node| node["id"].as_str().unwrap())
        .collect();
    let ours: std::collections::BTreeSet<&str> = graph["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|node| node["id"].as_str().unwrap())
        .collect();
    assert!(
        golden_ids.is_subset(&ours),
        "missing {:?}",
        golden_ids.difference(&ours).collect::<Vec<_>>()
    );
    assert!(
        !ours
            .iter()
            .any(|id| id.contains("with_capacity") || id.ends_with("_vec")),
        "phantom Vec node in {ours:?}"
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn blood_grammar_parses_fixture_sources() {
    let mut parser = tree_sitter::Parser::new();
    parser
        .set_language(&tree_sitter_blood::LANGUAGE.into())
        .unwrap();
    let source = include_str!("fixtures/blood/src/shapes.blood");
    let tree = parser.parse(source, None).unwrap();
    assert!(tree.root_node().child_count() > 0);
}
