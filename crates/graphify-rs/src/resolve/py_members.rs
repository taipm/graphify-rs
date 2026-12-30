// Ported from graphify/extract.py:6908-7466

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::resolve::calls::call_edge;
use crate::schema::{Confidence, FileExtraction, Node};

pub fn resolve(corpus: &mut FileExtraction) {
    let nodes: HashMap<&str, &Node> = corpus
        .nodes
        .iter()
        .map(|node| (node.id.as_ref(), node))
        .collect();
    let mut class_ids: HashMap<String, Vec<String>> = HashMap::new();
    let mut methods: HashMap<(String, String), Vec<String>> = HashMap::new();
    let mut owner_of = HashMap::new();
    let mut inherits: HashMap<String, Vec<String>> = HashMap::new();
    for edge in corpus
        .edges
        .iter()
        .filter(|edge| edge.relation.as_ref() == "inherits")
    {
        inherits
            .entry(edge.source.to_string())
            .or_default()
            .push(edge.target.to_string());
    }
    for edge in corpus
        .edges
        .iter()
        .filter(|edge| edge.relation.as_ref() == "method")
    {
        owner_of.insert(edge.target.to_string(), edge.source.to_string());
        if let Some(class) = nodes.get(edge.source.as_ref())
            && is_python(&class.source_file)
        {
            class_ids
                .entry(fold(&class.label))
                .or_default()
                .push(edge.source.to_string());
        }
        if let Some(method) = nodes.get(edge.target.as_ref()) {
            methods
                .entry((edge.source.to_string(), fold(&method.label)))
                .or_default()
                .push(edge.target.to_string());
        }
    }
    for ids in class_ids.values_mut() {
        ids.sort();
        ids.dedup();
    }
    let mut contains: HashMap<String, HashMap<String, Vec<String>>> = HashMap::new();
    let mut file_of = HashMap::new();
    for edge in corpus
        .edges
        .iter()
        .filter(|edge| edge.relation.as_ref() == "contains")
    {
        if let Some(child) = nodes.get(edge.target.as_ref()) {
            contains
                .entry(edge.source.to_string())
                .or_default()
                .entry(fold(&child.label))
                .or_default()
                .push(edge.target.to_string());
            file_of.insert(edge.target.to_string(), edge.source.to_string());
        }
    }
    let mut imported: HashMap<String, HashSet<String>> = HashMap::new();
    let mut aliases: HashMap<String, HashMap<String, String>> = HashMap::new();
    let mut reexports: HashMap<String, HashMap<String, HashSet<String>>> = HashMap::new();
    for edge in &corpus.edges {
        if matches!(edge.relation.as_ref(), "imports" | "imports_from") {
            imported
                .entry(edge.source.to_string())
                .or_default()
                .insert(edge.target.to_string());
            if let Some(alias) = &edge.local_alias {
                aliases
                    .entry(edge.source.to_string())
                    .or_default()
                    .insert(edge.target.to_string(), fold(alias));
            }
        }
        if edge.relation.as_ref() == "imports" {
            for name in &edge.python_reexport_names {
                reexports
                    .entry(edge.source.to_string())
                    .or_default()
                    .entry(name.clone())
                    .or_default()
                    .insert(edge.target.to_string());
            }
        }
    }
    let mut existing: HashSet<(String, String)> = corpus
        .edges
        .iter()
        .map(|edge| (edge.source.to_string(), edge.target.to_string()))
        .collect();
    let mut extra = Vec::new();
    for raw in &corpus.raw_calls {
        if !raw.is_member_call || !is_python(&raw.source_file) {
            continue;
        }
        let Some(callee) = Some(raw.callee.as_ref()).filter(|name| !name.is_empty()) else {
            continue;
        };
        if matches!(raw.receiver.as_deref(), Some("self" | "cls" | "super")) {
            if let Some(owner) = owner_of.get(raw.caller_nid.as_ref()) {
                let target = method_of(&methods, &nodes, owner, callee)
                    .or_else(|| inherited_method(&methods, &nodes, &inherits, owner, callee));
                if let Some(target) = target
                    && let Some(edge) =
                        member_edge(raw, target.as_ref(), Confidence::Extracted, &nodes)
                    && existing.insert((raw.caller_nid.to_string(), target.to_string()))
                {
                    extra.push(edge);
                }
            }
            continue;
        }
        if let Some(receiver_type) = raw.receiver_type.as_deref() {
            if let Some(classes) = class_ids.get(&fold(receiver_type))
                && classes.len() == 1
                && let Some(target) = method_of(&methods, &nodes, &classes[0], callee)
                && let Some(edge) = member_edge(raw, &target, Confidence::Inferred, &nodes)
                && existing.insert((raw.caller_nid.to_string(), target.to_string()))
            {
                extra.push(edge);
            }
            continue;
        }
        let Some(receiver) = raw.receiver.as_deref() else {
            continue;
        };
        if raw.python_receiver_local
            && !imported_receiver(
                &imported,
                raw.caller_nid.as_ref(),
                receiver,
                &file_of,
                &owner_of,
            )
        {
            continue;
        };
        if receiver.chars().next().is_some_and(char::is_uppercase) {
            let Some(classes) = class_ids.get(&fold(receiver)).filter(|ids| ids.len() == 1) else {
                continue;
            };
            if let Some(target) = method_of(&methods, &nodes, &classes[0], callee)
                && let Some(edge) = member_edge(raw, target.as_ref(), Confidence::Extracted, &nodes)
                && existing.insert((raw.caller_nid.to_string(), target.to_string()))
            {
                extra.push(edge);
            }
            continue;
        }
        let Some(caller_file) = file_node(raw.caller_nid.as_ref(), &file_of, &owner_of) else {
            continue;
        };
        let rkey = fold(receiver);
        let modules: Vec<&String> = imported
            .get(caller_file)
            .into_iter()
            .flatten()
            .filter(|target| contains.contains_key(*target) || reexports.contains_key(*target))
            .filter(|target| {
                module_key(nodes.get(target.as_str()).copied()) == rkey
                    || aliases.get(caller_file).and_then(|map| map.get(*target)) == Some(&rkey)
            })
            .collect();
        if modules.len() != 1 {
            // Upstream keys external plain imports by the caller's file node and
            // looks that key up with the direct `contains` parent only
            // (extract.py:7392-7397). A nested function's parent is its enclosing
            // function, and a method has no `contains` parent, so those calls
            // do not bind an external module.
            let Some(direct_file) = file_of
                .get(raw.caller_nid.as_ref())
                .filter(|parent| nodes.get(parent.as_str()).is_some_and(|node| is_file(node)))
            else {
                continue;
            };
            let external: Vec<String> = imported
                .get(direct_file.as_str())
                .into_iter()
                .flatten()
                .filter(|target| {
                    target.as_str() == receiver
                        || aliases
                            .get(direct_file.as_str())
                            .and_then(|map| map.get(*target))
                            == Some(&rkey)
                        || nodes.get(target.as_str()).is_some_and(|node| {
                            node.source_file.is_empty()
                                && (node.label.as_ref() == receiver || fold(&node.label) == rkey)
                        })
                })
                .cloned()
                .collect();
            if external.len() == 1
                && raw.python_receiver_shadowed == Some(false)
                && let Some(edge) = member_edge(raw, &external[0], Confidence::Extracted, &nodes)
                && existing.insert((raw.caller_nid.to_string(), external[0].to_string()))
            {
                extra.push(edge);
            }
            continue;
        }
        let target = module_member(&contains, &reexports, modules[0], callee).or_else(|| {
            nodes
                .get(modules[0].as_str())
                .filter(|node| node.source_file.is_empty())
                .map(|node| node.id.to_string())
        });
        if let Some(target) = target
            && let Some(edge) = member_edge(raw, &target, Confidence::Extracted, &nodes)
            && existing.insert((raw.caller_nid.to_string(), target.to_string()))
        {
            extra.push(edge);
        }
    }
    corpus.edges.extend(extra);
}

fn member_edge(
    raw: &crate::schema::RawCall,
    target: &str,
    confidence: Confidence,
    nodes: &HashMap<&str, &Node>,
) -> Option<crate::schema::Edge> {
    if raw.python_attr_read {
        let node = nodes.get(target)?;
        let property = node
            .metadata
            .as_ref()
            .and_then(|metadata| metadata.get("_py_property"))
            .and_then(|value| value.as_bool())
            .unwrap_or(false);
        let label = node
            .label
            .trim()
            .trim_start_matches('.')
            .trim_end_matches("()");
        if !property || label != raw.callee.as_ref() {
            return None;
        }
        let mut edge = call_edge(raw, target, confidence);
        edge.relation = Arc::from("references");
        edge.context = Some("property_read".to_owned());
        return Some(edge);
    }
    if raw.indirect {
        let node = nodes.get(target)?;
        if !node.callable || node.callable_class {
            return None;
        }
        let mut edge = call_edge(raw, target, Confidence::Inferred);
        edge.relation = Arc::from("indirect_call");
        edge.context = raw.context.clone();
        return Some(edge);
    }
    Some(call_edge(raw, target, confidence))
}

fn method_of(
    methods: &HashMap<(String, String), Vec<String>>,
    nodes: &HashMap<&str, &Node>,
    class: &str,
    callee: &str,
) -> Option<String> {
    let hits = methods.get(&(class.to_owned(), fold(callee)))?;
    let exact: Vec<&String> = hits
        .iter()
        .filter(|id| {
            nodes.get(id.as_str()).is_some_and(|node| {
                node.label
                    .trim()
                    .trim_start_matches('.')
                    .trim_end_matches("()")
                    == callee
            })
        })
        .collect();
    let chosen = if hits.len() > 1 {
        exact
    } else {
        hits.iter().collect()
    };
    (chosen.len() == 1).then(|| chosen[0].clone())
}

fn inherited_method(
    methods: &HashMap<(String, String), Vec<String>>,
    nodes: &HashMap<&str, &Node>,
    inherits: &HashMap<String, Vec<String>>,
    owner: &str,
    callee: &str,
) -> Option<String> {
    let mut current = owner.to_owned();
    let mut seen = HashSet::new();
    while seen.insert(current.clone()) {
        let bases = inherits.get(&current)?;
        if bases.len() != 1 {
            return None;
        }
        current = bases[0].clone();
        if let Some(target) = method_of(methods, nodes, &current, callee) {
            return Some(target);
        }
    }
    None
}

fn module_member(
    contains: &HashMap<String, HashMap<String, Vec<String>>>,
    reexports: &HashMap<String, HashMap<String, HashSet<String>>>,
    module: &str,
    callee: &str,
) -> Option<String> {
    if let Some(exported) = reexports.get(module).and_then(|names| names.get(callee)) {
        let targets: Vec<&String> = exported.iter().collect();
        return (targets.len() == 1).then(|| targets[0].clone());
    }
    let children = contains.get(module)?.get(&fold(callee))?;
    (children.len() == 1).then(|| children[0].clone())
}

fn file_node<'a>(
    caller: &'a str,
    file_of: &'a HashMap<String, String>,
    owner_of: &'a HashMap<String, String>,
) -> Option<&'a str> {
    let mut current = caller;
    let mut seen = HashSet::new();
    let mut parent = None;
    while seen.insert(current) {
        let up = file_of.get(current).or_else(|| owner_of.get(current));
        let Some(up) = up else {
            return Some(current);
        };
        parent = Some(current);
        current = up.as_str();
    }
    parent
}

fn imported_receiver(
    imported: &HashMap<String, HashSet<String>>,
    caller: &str,
    receiver: &str,
    file_of: &HashMap<String, String>,
    owner_of: &HashMap<String, String>,
) -> bool {
    file_node(caller, file_of, owner_of)
        .and_then(|file| imported.get(file))
        .is_some_and(|targets| targets.contains(receiver))
}

fn module_key(node: Option<&Node>) -> String {
    let Some(node) = node else {
        return String::new();
    };
    let name = node
        .source_file
        .rsplit('/')
        .next()
        .unwrap_or(&node.source_file);
    let stem = name
        .strip_suffix(".py")
        .or_else(|| name.strip_suffix(".pyi"))
        .unwrap_or(name);
    if stem == "__init__" {
        return String::new();
    }
    fold(stem)
}

fn fold(label: &str) -> String {
    label
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn is_file(node: &Node) -> bool {
    is_python(&node.source_file) && node.source_file.rsplit('/').next() == Some(node.label.as_ref())
}

fn is_python(path: &str) -> bool {
    path.ends_with(".py") || path.ends_with(".pyi")
}
