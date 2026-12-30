use std::cell::RefCell;
use std::collections::HashMap;

use crate::ids::{file_stem, make_id};
use crate::resolve::ts_parse::file_name;
use crate::schema::FileExtraction;

struct Lookup {
    nodes: HashMap<String, (String, String)>,
    folded: HashMap<(String, String), Vec<String>>,
    reexports: HashMap<String, Vec<String>>,
    named_reexports: std::collections::HashSet<(String, String)>,
}

thread_local! {
    static LOOKUP: RefCell<Option<Lookup>> = const { RefCell::new(None) };
}

pub(super) fn clear_lookup() {
    LOOKUP.with(|slot| *slot.borrow_mut() = None);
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
    symbols: &HashMap<(String, String), String>,
    corpus: &FileExtraction,
    target: &str,
    name: &str,
    seen: &mut Vec<String>,
) -> Option<String> {
    if LOOKUP.with(|slot| slot.borrow().is_none()) {
        LOOKUP.with(|slot| {
            *slot.borrow_mut() = Some(Lookup::new(corpus, symbols));
        });
    }
    if seen.iter().any(|item| item == target) || seen.len() > 12 {
        return None;
    }
    crate::resolve::ts_ops::bump(1);
    seen.push(target.to_owned());
    if let Some(id) = symbols.get(&(target.to_owned(), name.to_owned())) {
        return Some(id.clone());
    }
    let want = crate::ids::normalize_id(name);
    let folded = LOOKUP.with(|slot| {
        slot.borrow()
            .as_ref()
            .and_then(|lookup| {
                lookup
                    .folded
                    .get(&(target.to_owned(), want.clone()))
                    .cloned()
            })
            .unwrap_or_default()
    });
    if let [id] = folded.as_slice() {
        return Some(id.clone());
    }
    let file_id = make_id(&[&file_stem(target)]);
    let targets = LOOKUP.with(|slot| {
        slot.borrow()
            .as_ref()
            .and_then(|lookup| lookup.reexports.get(&file_id).cloned())
            .unwrap_or_default()
    });
    for edge_target in targets {
        let node = LOOKUP.with(|slot| {
            slot.borrow()
                .as_ref()
                .and_then(|lookup| lookup.nodes.get(&edge_target).cloned())
        });
        let Some((label, source_file)) = node else {
            continue;
        };
        if label.trim_end_matches("()") == name {
            return Some(edge_target);
        }
        let star = label == file_name(&source_file)
            && !LOOKUP.with(|slot| {
                slot.borrow().as_ref().is_some_and(|lookup| {
                    lookup
                        .named_reexports
                        .contains(&(target.to_owned(), source_file.clone()))
                })
            });
        if star && let Some(id) = lookup_export_seen(symbols, corpus, &source_file, name, seen) {
            return Some(id);
        }
    }
    None
}
