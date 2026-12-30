use std::{env, fs, process};

use graphify_rs::discover::discover;
use graphify_rs::extract_graph;

#[test]
fn enclosing_local_call_binds_the_unique_nested_function() {
    let root = env::temp_dir().join(format!("graphify-rs-py-scope-{}", process::id()));
    fs::create_dir_all(&root).unwrap();
    fs::write(
        root.join("cache.py"),
        "\
def matcher():
    def normalize_value(src):
        return src
    def source_identity(src):
        return src
    return normalize_value, source_identity

def scope():
    normalize_value, source_identity = matcher()
    def item(src):
        return normalize_value(src), source_identity(src)
    return item
",
    )
    .unwrap();
    let discovery = discover(&root);
    let graph = extract_graph(&root, &discovery.files).graph;
    let calls: Vec<_> = graph
        .links
        .iter()
        .filter(|edge| {
            edge.relation.as_ref() == "calls" && edge.source.as_ref() == "cache_scope_item"
        })
        .map(|edge| edge.target.as_ref())
        .collect();
    assert!(
        calls.contains(&"cache_matcher_normalize_value"),
        "{calls:?}"
    );
    assert!(
        calls.contains(&"cache_matcher_source_identity"),
        "{calls:?}"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn parameter_call_does_not_bind_a_same_named_nested_function() {
    let root = env::temp_dir().join(format!("graphify-rs-py-param-{}", process::id()));
    fs::create_dir_all(&root).unwrap();
    fs::write(
        root.join("engine.py"),
        "\
def extract():
    def add_edge():
        return 1
    return add_edge

def walk(add_edge):
    add_edge()
",
    )
    .unwrap();
    let discovery = discover(&root);
    let graph = extract_graph(&root, &discovery.files).graph;
    assert!(
        !graph.links.iter().any(|edge| {
            edge.relation.as_ref() == "calls"
                && edge.source.as_ref() == "engine_walk"
                && edge.target.as_ref() == "engine_extract_add_edge"
        }),
        "{:?}",
        graph.links
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn nested_callback_before_a_later_call_stays_an_indirect_call() {
    let root = env::temp_dir().join(format!("graphify-rs-py-callback-{}", process::id()));
    fs::create_dir_all(&root).unwrap();
    fs::write(
        root.join("watch.py"),
        "\
def same_graph(left, right):
    def encode(value):
        return value
    if map(encode, left) != map(encode, right):
        return False
    return encode(left) == encode(right)

def register(server):
    async def list_tools():
        return 1
    server.list_tools()(list_tools)
",
    )
    .unwrap();
    let discovery = discover(&root);
    let graph = extract_graph(&root, &discovery.files).graph;
    assert!(
        graph.links.iter().any(|edge| {
            edge.relation.as_ref() == "indirect_call"
                && edge.source.as_ref() == "watch_same_graph"
                && edge.target.as_ref() == "watch_same_graph_encode"
        }),
        "{:?}",
        graph.links
    );
    assert!(
        graph.links.iter().any(|edge| {
            edge.relation.as_ref() == "indirect_call"
                && edge.source.as_ref() == "watch_register"
                && edge.target.as_ref() == "watch_register_list_tools"
        }),
        "{:?}",
        graph.links
    );
    let _ = fs::remove_dir_all(&root);
}
