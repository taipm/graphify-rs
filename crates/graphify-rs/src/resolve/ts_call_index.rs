use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

use crate::schema::FileExtraction;
use crate::typescript::paths::resolve_specifier;

pub(super) struct CallIndex {
    pub(super) methods: HashSet<String>,
    constructors: HashMap<String, String>,
    file_ids: HashMap<String, String>,
    pub(super) file_nodes: HashSet<String>,
    imports_from: HashSet<(String, String)>,
}

impl CallIndex {
    pub(super) fn new(corpus: &FileExtraction) -> Self {
        let labels: HashMap<&str, &str> = corpus
            .nodes
            .iter()
            .map(|node| (node.id.as_str(), node.label.as_str()))
            .collect();
        let mut methods = HashSet::new();
        let mut constructors = HashMap::new();
        let mut imports_from = HashSet::new();
        for edge in &corpus.edges {
            if edge.relation == "method" {
                methods.insert(edge.target.clone());
                if labels.get(edge.target.as_str()) == Some(&".constructor()") {
                    constructors.insert(edge.source.clone(), edge.target.clone());
                }
            }
            if edge.relation == "imports_from" || edge.relation == "re_exports" {
                imports_from.insert((edge.source.clone(), edge.target.clone()));
            }
        }
        let mut file_ids = HashMap::new();
        let mut file_nodes = HashSet::new();
        for node in &corpus.nodes {
            if node.label == file_name(&node.source_file) {
                file_ids.insert(node.source_file.clone(), node.id.clone());
                file_nodes.insert(node.id.clone());
            }
        }
        Self {
            methods,
            constructors,
            file_ids,
            file_nodes,
            imports_from,
        }
    }

    pub(super) fn file_imported(&self, from: &str, to: &str) -> bool {
        let Some(from_id) = self.file_ids.get(from) else {
            return false;
        };
        let Some(to_id) = self.file_ids.get(to) else {
            return false;
        };
        self.imports_from
            .contains(&(from_id.clone(), to_id.clone()))
    }

    pub(super) fn constructor_id(&self, class_id: &str) -> Option<&str> {
        self.constructors.get(class_id).map(String::as_str)
    }
}

pub(super) fn local_imports(
    root: &Path,
    corpus: &FileExtraction,
) -> HashMap<(String, String), String> {
    let exports = crate::resolve::ts_imports::exports(root, corpus);
    let mut locals = HashMap::new();
    for path in crate::resolve::ts_imports::js_files(corpus) {
        let Ok(source) = fs::read_to_string(root.join(&path)) else {
            continue;
        };
        let Some(tree) = crate::resolve::ts_parse::parse(&path, &source) else {
            continue;
        };
        let mut stack = vec![tree.root_node()];
        while let Some(node) = stack.pop() {
            if node.kind() == "import_statement"
                && let Some(raw) = crate::resolve::ts_parse::module_of(node, &source)
                && let Some(module) = resolve_specifier(root, &path, &raw)
            {
                for (imported, local) in
                    crate::resolve::ts_parse::named_pairs(node, &source, "import_specifier")
                {
                    if let Some(id) = crate::resolve::ts_imports::lookup_export_ci(
                        &exports, corpus, &module, &imported,
                    ) {
                        locals.insert((path.clone(), local), id);
                    }
                }
            }
            for child in crate::syntax::children(node) {
                stack.push(child);
            }
        }
    }
    locals
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}
