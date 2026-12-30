// Ported from graphify/build.py:262-587 and graphify/build.py:1101-1413

use std::collections::{BTreeSet, HashMap, HashSet};
use std::{iter, mem};

use crate::ids::strip_diacritics_lower;
use crate::schema::{Edge, Evidence, FileExtraction, FileType, GraphJson, Node};
use std::sync::Arc;

const IMPORT_RELATIONS: [&str; 3] = ["imports", "imports_from", "re_exports"];

pub fn build(extractions: Vec<FileExtraction>) -> GraphJson {
    let mut nodes = Vec::new();
    let mut links = Vec::new();
    for extraction in extractions {
        nodes.extend(extraction.nodes);
        links.extend(extraction.edges);
    }

    dedupe_nodes(&mut nodes);
    disambiguate_file_labels(&mut nodes);
    mint_external_stubs(&mut nodes, &links);
    drop_dangling_edges(&nodes, &mut links);
    dedupe_edges(&mut links);

    for node in &mut nodes {
        node.norm_label = Some(strip_diacritics_lower(&node.label));
    }
    for link in &mut links {
        link.confidence_score
            .get_or_insert(link.confidence.default_score());
    }
    GraphJson::new(nodes, links)
}

fn dedupe_nodes(nodes: &mut Vec<Node>) {
    nodes.sort_by(|a, b| a.id.cmp(&b.id));
    nodes.dedup_by(|later, kept| {
        let duplicate = later.id == kept.id;
        if duplicate {
            mem::swap(later, kept);
        }
        duplicate
    });
}

fn disambiguate_file_labels(nodes: &mut [Node]) {
    let source_files: BTreeSet<String> = nodes
        .iter()
        .filter(|node| is_file_node(node))
        .map(|node| node.source_file.to_string())
        .collect();
    let mut suffix_counts: HashMap<&str, usize> = HashMap::new();
    for suffix in source_files.iter().flat_map(|path| path_suffixes(path)) {
        *suffix_counts.entry(suffix).or_default() += 1;
    }
    for node in nodes.iter_mut().filter(|node| is_file_node(node)) {
        let unique = path_suffixes(&node.source_file)
            .find(|suffix| suffix_counts.get(suffix) == Some(&1))
            .unwrap_or(&node.source_file);
        node.label = Arc::from(unique.to_owned());
    }
}

fn is_file_node(node: &Node) -> bool {
    !node.label.is_empty()
        && path_suffixes(&node.source_file).any(|suffix| suffix == node.label.as_ref())
}

fn path_suffixes(path: &str) -> impl Iterator<Item = &str> {
    path.rmatch_indices('/')
        .map(|(slash, _)| &path[slash + 1..])
        .chain(iter::once(path))
}

fn mint_external_stubs(nodes: &mut Vec<Node>, links: &[Edge]) {
    let declared: HashSet<&str> = nodes.iter().map(|node| node.id.as_ref()).collect();
    let missing: BTreeSet<&str> = links
        .iter()
        .filter(|link| IMPORT_RELATIONS.contains(&link.relation.as_ref()))
        .filter(|link| declared.contains(link.source.as_ref()))
        .map(|link| link.target.as_ref())
        .filter(|target| !declared.contains(target))
        .collect();
    nodes.extend(missing.into_iter().map(external_stub));
    nodes.sort_by(|a, b| a.id.cmp(&b.id));
}

fn external_stub(id: &str) -> Node {
    Node {
        id: Arc::from(id.to_owned()),
        label: Arc::from(id.to_owned()),
        file_type: FileType::Concept,
        node_type: Some("external".to_owned()),
        external: true,
        ..Node::default()
    }
}

fn drop_dangling_edges(nodes: &[Node], links: &mut Vec<Edge>) {
    let declared: HashSet<&str> = nodes.iter().map(|node| node.id.as_ref()).collect();
    links.retain(|link| {
        declared.contains(link.source.as_ref()) && declared.contains(link.target.as_ref())
    });
}

fn dedupe_edges(links: &mut Vec<Edge>) {
    links.sort_by(|a, b| identity(a).cmp(&identity(b)));
    links.dedup_by(|later, first| {
        let duplicate = identity(later) == identity(first);
        if duplicate {
            first.type_only &= later.type_only;
            let evidence = iter::once(evidence(later)).chain(mem::take(&mut later.also_seen));
            fold_evidence(first, evidence);
        }
        duplicate
    });
}

fn identity(edge: &Edge) -> (&str, &str, &str) {
    (&edge.source, &edge.target, &edge.relation)
}

pub(crate) fn fold_evidence(winner: &mut Edge, others: impl Iterator<Item = Evidence>) {
    let own = evidence(winner);
    let candidates = mem::take(&mut winner.also_seen).into_iter().chain(others);
    let mut kept: Vec<Evidence> = Vec::new();
    for candidate in candidates {
        if !repeats(&candidate, &own) && !kept.contains(&candidate) {
            kept.push(candidate);
        }
    }
    kept.sort_by(|a, b| {
        a.confidence
            .cmp(&b.confidence)
            .then_with(|| {
                a.confidence_score
                    .is_none()
                    .cmp(&b.confidence_score.is_none())
            })
            .then_with(|| score(a).total_cmp(&score(b)))
            .then_with(|| a.source_file.cmp(&b.source_file))
            .then_with(|| a.source_location.cmp(&b.source_location))
    });
    winner.also_seen = kept;
}

fn evidence(edge: &Edge) -> Evidence {
    Evidence {
        confidence: edge.confidence,
        confidence_score: edge.confidence_score,
        source_file: edge.source_file.clone().to_string(),
        source_location: edge.source_location.clone(),
    }
}

fn repeats(candidate: &Evidence, own: &Evidence) -> bool {
    candidate.confidence == own.confidence
        && (candidate.confidence_score.is_none()
            || candidate.confidence_score == own.confidence_score)
        && (candidate.source_file.is_empty() || candidate.source_file == own.source_file)
        && (candidate.source_location.is_none() || candidate.source_location == own.source_location)
}

fn score(evidence: &Evidence) -> f64 {
    evidence.confidence_score.unwrap_or(0.0)
}
