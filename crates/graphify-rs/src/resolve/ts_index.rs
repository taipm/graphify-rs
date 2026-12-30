use std::collections::HashMap;

use crate::schema::FileExtraction;

pub(super) struct GraphIndex {
    nodes: HashMap<String, usize>,
}

impl GraphIndex {
    pub fn new(corpus: &FileExtraction) -> Self {
        let mut nodes = HashMap::new();
        for (index, node) in corpus.nodes.iter().enumerate() {
            nodes.insert(node.id.to_string(), index);
        }
        Self { nodes }
    }

    pub fn node<'a>(
        &self,
        corpus: &'a FileExtraction,
        id: &str,
    ) -> Option<&'a crate::schema::Node> {
        corpus.nodes.get(*self.nodes.get(id)?)
    }
}
