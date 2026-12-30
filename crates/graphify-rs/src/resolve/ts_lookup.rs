use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use crate::ids::{file_stem, make_id};
use crate::resolve::ts_parse::file_name;
use crate::schema::FileExtraction;

pub(super) struct Lookup {
    nodes: HashMap<String, (String, String)>,
    folded: HashMap<(String, String), Vec<String>>,
    reexports: HashMap<String, Vec<String>>,
    named_reexports: std::collections::HashSet<(String, String)>,
}

static LOOKUP: std::sync::LazyLock<Mutex<HashMap<u64, Arc<Lookup>>>> =
    std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));

fn lookups() -> MutexGuard<'static, HashMap<u64, Arc<Lookup>>> {
    match LOOKUP.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

fn generation() -> u64 {
    crate::resolve::ts_parse::generation()
}

pub(super) fn clear_lookup() {
    lookups().remove(&generation());
}

pub(super) fn snapshot(
    corpus: &FileExtraction,
    symbols: &HashMap<(String, String), String>,
) -> Arc<Lookup> {
    let generation = generation();
    let mut lookups = lookups();
    if let Some(found) = lookups.get(&generation) {
        return found.clone();
    }
    let lookup = Arc::new(Lookup::new(corpus, symbols));
    lookups.insert(generation, lookup.clone());
    lookup
}

impl Lookup {
    fn new(corpus: &FileExtraction, symbols: &HashMap<(String, String), String>) -> Self {
        let mut nodes = HashMap::new();
        for node in &corpus.nodes {
            nodes.insert(
                node.id.to_string(),
                (node.label.to_string(), node.source_file.to_string()),
            );
        }
        let mut folded: HashMap<(String, String), Vec<String>> = HashMap::new();
        for ((file, label), id) in symbols {
            folded
                .entry((file.clone(), crate::ids::normalize_id(label)))
                .or_default()
                .push(id.clone());
        }
        let mut reexports: HashMap<String, Vec<String>> = HashMap::new();
        let mut named_reexports = std::collections::HashSet::new();
        for edge in &corpus.edges {
            if edge.relation != "re_exports".into() {
                continue;
            }
            reexports
                .entry(edge.source.to_string())
                .or_default()
                .push(edge.target.to_string());
            if let Some((label, file)) = nodes.get(edge.target.as_ref())
                && label != file_name(file)
            {
                named_reexports.insert((edge.source_file.to_string(), file.clone()));
            }
        }
        Self {
            nodes,
            folded,
            reexports,
            named_reexports,
        }
    }
}

pub(super) fn lookup_export_seen(
    lookup: &Lookup,
    symbols: &HashMap<(String, String), String>,
    target: &str,
    name: &str,
    seen: &mut Vec<String>,
) -> Option<String> {
    if seen.iter().any(|item| item == target) || seen.len() > 12 {
        return None;
    }
    crate::resolve::ts_ops::bump(1);
    seen.push(target.to_owned());
    if let Some(id) = symbols.get(&(target.to_owned(), name.to_owned())) {
        return Some(id.clone());
    }
    let want = crate::ids::normalize_id(name);
    let folded = lookup
        .folded
        .get(&(target.to_owned(), want))
        .cloned()
        .unwrap_or_default();
    if let [id] = folded.as_slice() {
        return Some(id.clone());
    }
    let file_id = make_id(&[&file_stem(target)]);
    let targets = lookup.reexports.get(&file_id).cloned().unwrap_or_default();
    for edge_target in targets {
        let Some((label, source_file)) = lookup.nodes.get(&edge_target).cloned() else {
            continue;
        };
        if label.trim_end_matches("()") == name {
            return Some(edge_target);
        }
        let star = label == file_name(&source_file)
            && !lookup
                .named_reexports
                .contains(&(target.to_owned(), source_file.clone()));
        if star && let Some(id) = lookup_export_seen(lookup, symbols, &source_file, name, seen) {
            return Some(id);
        }
    }
    None
}

pub(super) fn folded_ids(lookup: &Lookup, target: &str, name: &str) -> Vec<String> {
    let want = crate::ids::normalize_id(name);
    lookup
        .folded
        .get(&(target.to_owned(), want))
        .cloned()
        .unwrap_or_default()
}
