use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::{env, fs, process};

use graphify_rs::discover::discover;
use graphify_rs::{Extracted, extract_graph};
use serde_json::Value;

struct Corpus(PathBuf);

impl Corpus {
    fn empty(name: &str) -> Self {
        let root = env::temp_dir().join(format!("graphify-rs-py-{name}-{}", process::id()));
        fs::create_dir_all(&root).unwrap();
        Self(root)
    }

    fn fixture(name: &str, folder: &str) -> Self {
        let corpus = Self::empty(name);
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(folder);
        copy_tree(&fixture, &corpus.0);
        corpus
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

fn rows(items: &Value) -> BTreeSet<String> {
    items
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item.get("external").is_none())
        .map(|item| {
            let mut row = item.clone();
            row.as_object_mut().unwrap().remove("community");
            row.to_string()
        })
        .collect()
}

fn assert_same_rows(ours: &Value, python: &Value) {
    let (ours, python) = (rows(ours), rows(python));
    let missing: Vec<&String> = python.difference(&ours).collect();
    let extra: Vec<&String> = ours.difference(&python).collect();
    assert!(
        missing.is_empty() && extra.is_empty(),
        "missing: {missing:#?}\nextra: {extra:#?}"
    );
}

fn golden() -> Value {
    serde_json::from_str(include_str!("fixtures/python/graph.golden.json")).unwrap()
}

#[test]
fn kit_nodes_match_python_graphify() {
    let extracted = Corpus::fixture("golden-nodes", "python").extract();
    assert_eq!(extracted.warnings, Vec::<String>::new());
    let graph = serde_json::to_value(extracted.graph).unwrap();
    assert_same_rows(&graph["nodes"], &golden()["nodes"]);
}

#[test]
fn kit_edges_match_python_graphify() {
    let extracted = Corpus::fixture("golden-edges", "python").extract();
    let graph = serde_json::to_value(extracted.graph).unwrap();
    let extracted_edges = |graph: &Value| {
        let links: Vec<Value> = graph["links"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|edge| edge["confidence"] == "EXTRACTED")
            .cloned()
            .collect();
        Value::Array(links)
    };
    assert_same_rows(&extracted_edges(&graph), &extracted_edges(&golden()));
}

#[test]
fn kit_inferred_edges_match_python_graphify() {
    let extracted = Corpus::fixture("golden-inferred", "python").extract();
    let graph = serde_json::to_value(extracted.graph).unwrap();
    let inferred = |graph: &Value| {
        let links: Vec<Value> = graph["links"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|edge| edge["confidence"] == "INFERRED")
            .cloned()
            .collect();
        Value::Array(links)
    };
    assert_same_rows(&inferred(&graph), &inferred(&golden()));
}

#[test]
fn inferred_category_goldens_match_python_graphify() {
    for name in ["unique", "indirect", "uses", "alias", "property"] {
        let extracted = Corpus::fixture(
            &format!("inferred-{name}"),
            &format!("python_inferred/{name}"),
        )
        .extract();
        let graph = extracted.graph;
        let golden: Value = serde_json::from_str(
            &fs::read_to_string(
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("tests/fixtures/python_inferred")
                    .join(name)
                    .join("graph.golden.json"),
            )
            .unwrap(),
        )
        .unwrap();
        let inferred = |links: &[graphify_rs::schema::Edge]| {
            let mut rows: Vec<(String, String, String)> = links
                .iter()
                .filter(|edge| edge.confidence == graphify_rs::schema::Confidence::Inferred)
                .map(|edge| {
                    (
                        edge.source.to_string(),
                        edge.target.to_string(),
                        edge.relation.to_string(),
                    )
                })
                .collect();
            rows.sort();
            rows
        };
        let expected: Vec<(String, String, String)> = golden["links"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|edge| edge["confidence"] == "INFERRED")
            .map(|edge| {
                (
                    edge["source"].as_str().unwrap().to_owned(),
                    edge["target"].as_str().unwrap().to_owned(),
                    edge["relation"].as_str().unwrap().to_owned(),
                )
            })
            .collect();
        let mut expected = expected;
        expected.sort();
        assert_eq!(inferred(&graph.links), expected, "{name}");
    }
}

#[test]
fn python_output_satisfies_the_schema() {
    let extracted = Corpus::fixture("schema", "python").extract();
    let graph = serde_json::to_value(extracted.graph).unwrap();
    let nodes = graph["nodes"].as_array().unwrap();
    let links = graph["links"].as_array().unwrap();
    assert!(!nodes.is_empty() && !links.is_empty());
    let ids: HashSet<&str> = nodes
        .iter()
        .map(|node| node["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids.len(), nodes.len());
    for node in nodes {
        for field in ["id", "label", "norm_label"] {
            assert!(!node[field].as_str().unwrap().is_empty(), "{field}: {node}");
        }
        assert!(node["source_file"].is_string(), "{node}");
    }
    for link in links {
        for endpoint in ["source", "target"] {
            assert!(ids.contains(link[endpoint].as_str().unwrap()), "{link}");
        }
        assert!(link["confidence_score"].as_f64().is_some(), "{link}");
    }
}

#[test]
fn classes_inheritance_methods_nested_functions_decorators_annotations_and_imports() {
    let extracted = Corpus::fixture("cases", "python_cases").extract();
    let graph = extracted.graph;
    let labels: HashSet<&str> = graph.nodes.iter().map(|node| node.label.as_ref()).collect();
    for label in [
        "Base",
        "Child",
        ".ping()",
        "outer()",
        "inner()",
        "deco()",
        "annotated()",
    ] {
        assert!(labels.contains(label), "missing {label}");
    }
    let relations: HashSet<(&str, &str, &str)> = graph
        .links
        .iter()
        .map(|edge| {
            (
                edge.source.as_ref(),
                edge.target.as_ref(),
                edge.relation.as_ref(),
            )
        })
        .collect();
    assert!(
        graph
            .links
            .iter()
            .any(|edge| edge.relation.as_ref() == "inherits"),
        "missing inherits"
    );
    assert!(
        graph
            .links
            .iter()
            .any(|edge| edge.relation.as_ref() == "method"),
        "missing method"
    );
    assert!(
        graph
            .links
            .iter()
            .any(|edge| edge.relation.as_ref() == "references"
                && edge.context.as_deref() == Some("decorator")),
        "missing decorator reference"
    );
    assert!(
        graph.links.iter().any(|edge| {
            edge.relation.as_ref() == "uses"
                && matches!(
                    edge.context.as_deref(),
                    Some("parameter_type" | "return_type")
                )
        }),
        "missing annotation reference"
    );
    assert!(
        graph
            .links
            .iter()
            .any(|edge| edge.relation.as_ref() == "imports_from"
                || edge.relation.as_ref() == "imports"),
        "missing import"
    );
    assert!(
        graph
            .links
            .iter()
            .any(|edge| edge.relation.as_ref() == "calls"),
        "missing call"
    );
    let _ = relations;
}

#[test]
fn nested_function_annotations_are_not_references() {
    let corpus = Corpus::empty("nested-ann");
    fs::write(
        corpus.0.join("mod.py"),
        "class Base:\n    pass\n\ndef outer(value: Base) -> Base:\n    def inner(item: Base) -> Base:\n        return item\n    return inner(value)\n",
    )
    .unwrap();
    let graph = corpus.extract().graph;
    let outer = graph
        .nodes
        .iter()
        .find(|node| node.label.as_ref() == "outer()")
        .map(|node| node.id.to_string());
    let inner = graph
        .nodes
        .iter()
        .find(|node| node.label.as_ref() == "inner()")
        .map(|node| node.id.to_string());
    let base = graph
        .nodes
        .iter()
        .find(|node| node.label.as_ref() == "Base")
        .map(|node| node.id.to_string());
    let (Some(outer), Some(inner), Some(base)) = (outer, inner, base) else {
        panic!("missing nodes");
    };
    assert!(
        graph.links.iter().any(|edge| {
            edge.source.as_ref() == outer
                && edge.target.as_ref() == base
                && edge.relation.as_ref() == "references"
                && matches!(
                    edge.context.as_deref(),
                    Some("parameter_type" | "return_type")
                )
        }),
        "top-level annotation missing"
    );
    assert!(
        graph.links.iter().all(|edge| {
            !(edge.source.as_ref() == inner
                && edge.relation.as_ref() == "references"
                && matches!(
                    edge.context.as_deref(),
                    Some("parameter_type" | "return_type" | "generic_arg")
                ))
        }),
        "nested annotation leaked: {:?}",
        graph.links
    );
}

#[test]
fn unresolved_package_import_keeps_annotation_on_the_stub() {
    let corpus = Corpus::empty("unresolved-ann");
    fs::write(corpus.0.join("models.py"), "class _Foo:\n    pass\n").unwrap();
    fs::write(
        corpus.0.join("app.py"),
        "from pkg.models import _Foo\n\ndef use(value: _Foo) -> _Foo:\n    return value\n",
    )
    .unwrap();
    let graph = corpus.extract().graph;
    let stub = graph
        .nodes
        .iter()
        .find(|node| node.label.as_ref() == "_Foo" && node.source_file.is_empty());
    let class = graph
        .nodes
        .iter()
        .find(|node| node.label.as_ref() == "_Foo" && node.source_file.as_ref() == "models.py");
    let user = graph
        .nodes
        .iter()
        .find(|node| node.label.as_ref() == "use()");
    let (Some(stub), Some(class), Some(user)) = (stub, class, user) else {
        panic!("missing nodes: {:?}", graph.nodes);
    };
    assert_eq!(stub.id.as_ref(), "foo");
    assert!(
        graph.links.iter().any(|edge| {
            edge.source.as_ref() == user.id.as_ref()
                && edge.target.as_ref() == stub.id.as_ref()
                && edge.relation.as_ref() == "references"
                && matches!(
                    edge.context.as_deref(),
                    Some("parameter_type" | "return_type")
                )
        }),
        "annotation left the stub: {:?}",
        graph.links
    );
    assert!(
        graph.links.iter().all(|edge| {
            !(edge.source.as_ref() == user.id.as_ref()
                && edge.target.as_ref() == class.id.as_ref()
                && edge.relation.as_ref() == "references")
        }),
        "annotation rewired onto the class"
    );
}

#[test]
fn aliased_and_relative_imports_resolve_across_files() {
    let corpus = Corpus::empty("aliases");
    fs::write(
        corpus.0.join("util.py"),
        "def normalize(v):\n    return v\n",
    )
    .unwrap();
    fs::write(
        corpus.0.join("app.py"),
        "from util import normalize as norm\n\ndef run():\n    return norm(1)\n",
    )
    .unwrap();
    let graph = corpus.extract().graph;
    let calls: Vec<(&str, &str)> = graph
        .links
        .iter()
        .filter(|edge| edge.relation.as_ref() == "calls")
        .map(|edge| (edge.source.as_ref(), edge.target.as_ref()))
        .collect();
    assert_eq!(calls, [("app_run", "util_normalize")]);
}

#[test]
fn external_module_calls_match_python_graphify() {
    let extracted = Corpus::fixture("external-calls", "python_external").extract();
    let graph = serde_json::to_value(extracted.graph).unwrap();
    let golden: Value =
        serde_json::from_str(include_str!("fixtures/python_external/graph.golden.json")).unwrap();
    assert_eq!(
        normalized(&graph["nodes"], "id"),
        normalized(&golden["nodes"], "id")
    );
    assert_eq!(
        normalized_links(&graph["links"]),
        normalized_links(&golden["links"])
    );
}

fn normalized(items: &Value, key: &str) -> Vec<Value> {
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
    rows.sort_by(|left, right| left[key].as_str().cmp(&right[key].as_str()));
    rows
}

fn normalized_links(items: &Value) -> Vec<Value> {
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
    rows
}

#[test]
fn function_body_imports_are_extracted() {
    let corpus = Corpus::empty("body-import");
    fs::write(
        corpus.0.join("util.py"),
        "def normalize(v):\n    return v\n",
    )
    .unwrap();
    fs::write(
        corpus.0.join("app.py"),
        "def run():\n    from util import normalize\n    return normalize(1)\n",
    )
    .unwrap();
    let graph = corpus.extract().graph;
    assert!(
        graph.links.iter().any(|edge| {
            edge.relation.as_ref() == "imports"
                && edge.source.as_ref() == "app"
                && edge.target.as_ref() == "util_normalize"
        }),
        "{:?}",
        graph.links
    );
    assert!(
        graph.links.iter().any(|edge| {
            edge.relation.as_ref() == "calls"
                && edge.source.as_ref() == "app_run"
                && edge.target.as_ref() == "util_normalize"
        }),
        "{:?}",
        graph.links
    );
}
