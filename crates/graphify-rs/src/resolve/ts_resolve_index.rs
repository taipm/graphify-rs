use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::schema::FileExtraction;

type IndexCache = HashMap<u64, (usize, usize, Arc<TsResolveIndex>)>;

static INDEX: std::sync::LazyLock<Mutex<IndexCache>> =
    std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));

fn indexes() -> MutexGuard<'static, IndexCache> {
    match INDEX.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

fn generation() -> u64 {
    crate::resolve::ts_parse::generation()
}

pub(super) fn clear() {
    indexes().remove(&generation());
}

pub(super) fn invalidate_edges() {
    if let Some((_, edges, _)) = indexes().get_mut(&generation()) {
        *edges = usize::MAX;
    }
}

pub(super) fn current(corpus: &FileExtraction) -> Arc<TsResolveIndex> {
    let generation = generation();
    let mut indexes = indexes();
    if let Some((nodes, edges, index)) = indexes.get(&generation)
        && *nodes == corpus.nodes.len()
        && *edges == corpus.edges.len()
    {
        return index.clone();
    }
    if let Some((nodes, edges, index)) = indexes.get_mut(&generation)
        && *nodes == corpus.nodes.len()
        && *edges < corpus.edges.len()
        && *edges != usize::MAX
        && Arc::get_mut(index).is_some()
    {
        let start = *edges;
        if let Some(index) = Arc::get_mut(index) {
            index.extend(corpus, start);
        }
        *edges = corpus.edges.len();
        return index.clone();
    }
    if let Some((nodes, edges, index)) = indexes.get_mut(&generation)
        && *nodes == corpus.nodes.len()
        && Arc::get_mut(index).is_some()
    {
        if let Some(index) = Arc::get_mut(index) {
            index.rebuild_edges(corpus);
        }
        *edges = corpus.edges.len();
        return index.clone();
    }
    let index = Arc::new(TsResolveIndex::build(corpus));
    indexes.insert(
        generation,
        (corpus.nodes.len(), corpus.edges.len(), index.clone()),
    );
    index
}

#[derive(Clone)]
pub(super) struct NodeInfo {
    pub label: Arc<str>,
    pub file: Arc<str>,
    pub callable: bool,
    pub callable_class: bool,
}

pub(super) struct TsResolveIndex {
    pub nodes: HashMap<Arc<str>, NodeInfo>,
    pub node_slot: HashMap<Arc<str>, usize>,
    pub by_file_name: HashMap<Arc<str>, HashMap<String, Vec<Arc<str>>>>,
    pub exact_file: HashMap<Arc<str>, HashMap<Arc<str>, Arc<str>>>,
    pub by_name: HashMap<String, Vec<Arc<str>>>,
    pub methods: HashMap<(String, String), String>,
    pub imports: HashMap<Arc<str>, Vec<Arc<str>>>,
    pub import_targets: HashMap<Arc<str>, Vec<Arc<str>>>,
    pub reexports: HashMap<Arc<str>, Vec<Arc<str>>>,
    pub call_imports: HashSet<(Arc<str>, Arc<str>)>,
    pub out_edges: HashMap<Arc<str>, Vec<usize>>,
    pub in_edges: HashMap<Arc<str>, Vec<usize>>,
}

impl TsResolveIndex {
    pub(super) fn build(corpus: &FileExtraction) -> Self {
        let mut nodes = HashMap::with_capacity(corpus.nodes.len());
        let mut node_slot = HashMap::with_capacity(corpus.nodes.len());
        let mut by_file_name: HashMap<Arc<str>, HashMap<String, Vec<Arc<str>>>> = HashMap::new();
        let mut exact_file: HashMap<Arc<str>, HashMap<Arc<str>, Arc<str>>> = HashMap::new();
        let mut by_name: HashMap<String, Vec<Arc<str>>> = HashMap::new();
        crate::resolve::ts_ops::bump(corpus.nodes.len() as u64);
        for (slot, node) in corpus.nodes.iter().enumerate() {
            let label = node.label.trim_end_matches("()").to_owned();
            node_slot.insert(node.id.clone(), slot);
            by_file_name
                .entry(node.source_file.clone())
                .or_default()
                .entry(label.clone())
                .or_default()
                .push(node.id.clone());
            exact_file
                .entry(node.source_file.clone())
                .or_default()
                .entry(node.label.clone())
                .or_insert_with(|| node.id.clone());
            by_name.entry(label).or_default().push(node.id.clone());
            nodes.insert(
                node.id.clone(),
                NodeInfo {
                    label: node.label.clone(),
                    file: node.source_file.clone(),
                    callable: node.callable,
                    callable_class: node.callable_class,
                },
            );
        }
        let mut methods = HashMap::new();
        let mut imports: HashMap<Arc<str>, Vec<Arc<str>>> = HashMap::new();
        let mut import_targets: HashMap<Arc<str>, Vec<Arc<str>>> = HashMap::new();
        let mut reexports: HashMap<Arc<str>, Vec<Arc<str>>> = HashMap::new();
        let mut call_imports = HashSet::new();
        let mut out_edges: HashMap<Arc<str>, Vec<usize>> =
            HashMap::with_capacity(corpus.nodes.len());
        let mut in_edges: HashMap<Arc<str>, Vec<usize>> =
            HashMap::with_capacity(corpus.nodes.len());
        crate::resolve::ts_ops::bump(corpus.edges.len() as u64);
        for (slot, edge) in corpus.edges.iter().enumerate() {
            out_edges.entry(edge.source.clone()).or_default().push(slot);
            in_edges.entry(edge.target.clone()).or_default().push(slot);
            match edge.relation.as_ref() {
                "method" => {
                    if let Some(method) = nodes.get(edge.target.as_ref()) {
                        let name = method
                            .label
                            .trim_start_matches('.')
                            .trim_end_matches("()")
                            .to_owned();
                        methods.insert((edge.source.to_string(), name), edge.target.to_string());
                    }
                }
                "imports" => {
                    imports
                        .entry(edge.source_file.clone())
                        .or_default()
                        .push(edge.target.clone());
                    import_targets
                        .entry(edge.source_file.clone())
                        .or_default()
                        .push(edge.target.clone());
                }
                "imports_from" => {
                    imports
                        .entry(edge.source_file.clone())
                        .or_default()
                        .push(edge.target.clone());
                    call_imports.insert((edge.source.clone(), edge.target.clone()));
                }
                "re_exports" => {
                    reexports
                        .entry(edge.source_file.clone())
                        .or_default()
                        .push(edge.target.clone());
                    call_imports.insert((edge.source.clone(), edge.target.clone()));
                }
                _ => {}
            }
        }
        Self {
            nodes,
            node_slot,
            by_file_name,
            exact_file,
            by_name,
            methods,
            imports,
            import_targets,
            reexports,
            call_imports,
            out_edges,
            in_edges,
        }
    }

    fn rebuild_edges(&mut self, corpus: &FileExtraction) {
        self.methods.clear();
        self.imports.clear();
        self.import_targets.clear();
        self.reexports.clear();
        self.call_imports.clear();
        self.out_edges.clear();
        self.in_edges.clear();
        self.extend(corpus, 0);
    }

    fn extend(&mut self, corpus: &FileExtraction, start: usize) {
        crate::resolve::ts_ops::bump((corpus.edges.len() - start) as u64);
        for (offset, edge) in corpus.edges[start..].iter().enumerate() {
            self.record_edge(start + offset, edge);
        }
    }

    fn record_edge(&mut self, slot: usize, edge: &crate::schema::Edge) {
        self.out_edges
            .entry(edge.source.clone())
            .or_default()
            .push(slot);
        self.in_edges
            .entry(edge.target.clone())
            .or_default()
            .push(slot);
        match edge.relation.as_ref() {
            "method" => {
                if let Some(method) = self.nodes.get(edge.target.as_ref()) {
                    let name = method
                        .label
                        .trim_start_matches('.')
                        .trim_end_matches("()")
                        .to_owned();
                    self.methods
                        .insert((edge.source.to_string(), name), edge.target.to_string());
                }
            }
            "imports" => {
                self.imports
                    .entry(edge.source_file.clone())
                    .or_default()
                    .push(edge.target.clone());
                self.import_targets
                    .entry(edge.source_file.clone())
                    .or_default()
                    .push(edge.target.clone());
            }
            "imports_from" => {
                self.imports
                    .entry(edge.source_file.clone())
                    .or_default()
                    .push(edge.target.clone());
                self.call_imports
                    .insert((edge.source.clone(), edge.target.clone()));
            }
            "re_exports" => {
                self.reexports
                    .entry(edge.source_file.clone())
                    .or_default()
                    .push(edge.target.clone());
                self.call_imports
                    .insert((edge.source.clone(), edge.target.clone()));
            }
            _ => {}
        }
    }

    pub(super) fn node(&self, id: &str) -> Option<&NodeInfo> {
        self.nodes.get(id)
    }

    pub(super) fn ids_in_file(&self, file: &str, name: &str) -> &[Arc<str>] {
        self.by_file_name
            .get(file)
            .and_then(|names| names.get(name))
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub(super) fn exact_in_file(&self, file: &str, name: &str) -> Option<&str> {
        self.exact_file
            .get(file)
            .and_then(|names| names.get(name))
            .map(AsRef::as_ref)
    }
}
