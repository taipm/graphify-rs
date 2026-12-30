// Ported from graphify/extract.py:5459-5528, graphify/extract.py:5779-6113
// and graphify/extract.py:15672-15693

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use crate::discover::Language;
use crate::resolve::crates::Crates;
use crate::resolve::paths::language;
use crate::schema::{Confidence, Edge, FileExtraction, FileType, Node};
use crate::syntax::is_identifier;

const SUPERTYPE_RELATIONS: [&str; 3] = ["inherits", "implements", "extends"];

pub fn rewire(corpus: &mut FileExtraction, stubs: &[Stub], crates: &Crates, root: &Path) {
    let answers = answers(corpus, stubs, crates);
    let aliases = alias_files(root, corpus);
    let unresolved = corpus.python_unresolved.clone();
    let labels: HashMap<&str, &str> = corpus
        .nodes
        .iter()
        .map(|node| (node.id.as_ref(), node.label.as_ref()))
        .collect();
    let files: HashMap<&str, &str> = corpus
        .nodes
        .iter()
        .map(|node| (node.id.as_ref(), node.source_file.as_ref()))
        .collect();
    for edge in &mut corpus.edges {
        let spoken = language(&edge.source_file);
        if let Some(definition) = answers
            .get(edge.source.as_ref())
            .and_then(|answer| answer.any_file.as_ref())
            .filter(|definition| definition.is_reachable_from(spoken))
        {
            edge.source = Arc::from(definition.id.as_str());
        }
        let Some(answer) = answers.get(edge.target.as_ref()) else {
            continue;
        };
        let definition = answer
            .by_file
            .get(edge.source_file.as_ref())
            .unwrap_or(&answer.any_file);
        if let Some(definition) = definition
            && definition.is_reachable_from(spoken)
        {
            if blocked_annotation(
                edge,
                &labels,
                &files,
                &unresolved,
                &aliases,
                definition,
                root,
            ) {
                continue;
            }
            edge.target = Arc::from(definition.id.as_str());
            if answer.by_name_only {
                edge.confidence = Confidence::Inferred;
            }
        }
    }
    let referenced: HashSet<&str> = corpus
        .edges
        .iter()
        .flat_map(|edge| [edge.source.as_ref(), edge.target.as_ref()])
        .collect();
    corpus.nodes.retain(|node| {
        let replaced = answers
            .get(node.id.as_ref())
            .is_some_and(|answer| answer.any_file.is_some());
        !replaced || referenced.contains(node.id.as_ref())
    });
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Definition {
    id: String,
    language: Option<Language>,
}

impl Definition {
    fn is_reachable_from(&self, language: Option<Language>) -> bool {
        self.language.is_none() || language.is_none() || self.language == language
    }
}

#[derive(Debug, Default)]
struct Answer {
    any_file: Option<Definition>,
    by_file: HashMap<String, Option<Definition>>,
    by_name_only: bool,
}

#[derive(Debug, Clone)]
pub struct Stub {
    id: String,
    label: String,
    origin: String,
    roots: BTreeSet<String>,
}

#[derive(Debug, Default)]
struct Usage {
    languages: Vec<Language>,
    as_supertype: bool,
}

fn answers(corpus: &FileExtraction, stubs: &[Stub], crates: &Crates) -> HashMap<String, Answer> {
    let usages = usages(stubs, &corpus.edges);
    let definitions = Definitions::new(corpus, crates);
    let vouched: HashSet<&str> = corpus
        .edges
        .iter()
        .filter(|edge| local_name(edge).is_some())
        .map(|edge| edge.target.as_ref())
        .collect();

    let mut answers: HashMap<String, Answer> = HashMap::new();
    for stub in stubs {
        let usage = usages.get(stub.id.as_str());
        let definition = definitions
            .find(stub, usage)
            .filter(|node| node.id.as_ref() != stub.id)
            .map(|node| Definition {
                id: node.id.clone().to_string(),
                language: language(&node.source_file),
            });
        let answer = answers.entry(stub.id.clone()).or_default();
        let is_rust = language(&stub.origin) == Some(Language::Rust);
        if is_rust {
            answer
                .by_file
                .entry(stub.origin.clone())
                .and_modify(|earlier| {
                    if *earlier != definition {
                        *earlier = None;
                    }
                })
                .or_insert_with(|| definition.clone());
        }
        let scoped = stub
            .roots
            .iter()
            .any(|root| root == "crate" || definitions.packages.contains(root.as_str()));
        answer.by_name_only = is_rust && !scoped && !vouched.contains(stub.id.as_str());
        if definition.is_some() {
            answer.any_file = definition;
        }
    }
    answers
}

fn blocked_annotation(
    edge: &Edge,
    labels: &HashMap<&str, &str>,
    files: &HashMap<&str, &str>,
    unresolved: &HashMap<String, HashMap<String, String>>,
    aliases: &HashMap<String, HashSet<String>>,
    definition: &Definition,
    root: &Path,
) -> bool {
    if unresolved.is_empty()
        || edge.relation.as_ref() != "references"
        || !matches!(
            edge.context.as_deref(),
            Some("parameter_type" | "return_type" | "generic_arg")
        )
        || edge.source_file.is_empty()
    {
        return false;
    }
    let Some(label) = labels.get(edge.target.as_ref()) else {
        return false;
    };
    let Some(module) = unresolved
        .get(edge.source_file.as_ref())
        .and_then(|bindings| bindings.get(*label))
    else {
        return false;
    };
    let candidates = aliases.get(&crate::ids::make_id(&[module]));
    let candidate = files.get(definition.id.as_str()).copied().unwrap_or("");
    let candidate_path = root.join(candidate);
    let candidate_key = candidate_path.to_string_lossy();
    candidate.is_empty()
        || candidates.is_none_or(|files| {
            files.len() != 1
                || !(files.contains(candidate) || files.contains(candidate_key.as_ref()))
        })
}

fn alias_files(root: &Path, corpus: &FileExtraction) -> HashMap<String, HashSet<String>> {
    let mut aliases: HashMap<String, HashSet<String>> = HashMap::new();
    for node in &corpus.nodes {
        if !node.source_file.ends_with(".py")
            || node.label.as_ref() != file_label(&node.source_file)
        {
            continue;
        }
        let path = root.join(node.source_file.as_ref());
        let module_path = if path.file_name().and_then(|name| name.to_str()) == Some("__init__.py")
        {
            path.parent().unwrap_or(&path).to_path_buf()
        } else {
            path.with_extension("")
        };
        let mut roots = vec![root.to_path_buf()];
        for ancestor in path.ancestors().skip(1) {
            if ancestor == root {
                break;
            }
            if !ancestor.join("__init__.py").is_file() {
                roots.push(ancestor.to_path_buf());
            }
        }
        for candidate_root in roots {
            let Ok(relative) = module_path.strip_prefix(&candidate_root) else {
                continue;
            };
            let parts: Vec<&str> = relative
                .components()
                .filter_map(|part| part.as_os_str().to_str())
                .collect();
            if parts.is_empty() || parts.iter().any(|part| !crate::syntax::is_identifier(part)) {
                continue;
            }
            aliases
                .entry(crate::ids::make_id(&[&parts.join(".")]))
                .or_default()
                .insert(path.to_string_lossy().into_owned());
        }
    }
    aliases
}

fn file_label(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn local_name(edge: &Edge) -> Option<&str> {
    edge.rust_use.as_ref()?.local_name.as_deref()
}

pub fn collect(corpus: &FileExtraction) -> Vec<Stub> {
    let (defined, sourceless): (Vec<&Node>, Vec<&Node>) = corpus
        .nodes
        .iter()
        .partition(|node| !node.source_file.is_empty());
    let mut stubs: Vec<Stub> = sourceless
        .iter()
        .map(|node| Stub {
            id: node.id.clone().to_string(),
            label: node.label.clone().to_string(),
            origin: node.origin_file.clone().unwrap_or_default(),
            roots: node.rust_use_roots.clone(),
        })
        .collect();
    let present: HashSet<(&str, &str)> = sourceless
        .iter()
        .map(|node| {
            let origin = node.origin_file.as_deref().unwrap_or_default();
            (node.id.as_ref(), origin)
        })
        .collect();
    let mut imported: HashMap<(&str, &str), usize> = HashMap::new();
    for edge in &corpus.edges {
        let Some(label) = local_name(edge).filter(|name| is_identifier(name)) else {
            continue;
        };
        let key = (edge.target.as_ref(), edge.source_file.as_ref());
        if present.contains(&key) {
            continue;
        }
        let stub = Stub {
            id: edge.target.clone().to_string(),
            label: label.to_owned(),
            origin: edge.source_file.clone().to_string(),
            roots: BTreeSet::from(["crate".to_owned()]),
        };
        if let Some(earlier) = imported.get(&key).and_then(|index| stubs.get_mut(*index)) {
            *earlier = stub;
        } else {
            imported.insert(key, stubs.len());
            stubs.push(stub);
        }
    }
    let defined: HashSet<&str> = defined.iter().map(|node| node.id.as_ref()).collect();
    stubs.retain(|stub| !defined.contains(stub.id.as_str()) && !label_key(&stub.label).is_empty());
    stubs
}

fn usages<'c>(stubs: &'c [Stub], edges: &[Edge]) -> HashMap<&'c str, Usage> {
    let mut usages: HashMap<&str, Usage> = stubs
        .iter()
        .map(|stub| (stub.id.as_str(), Usage::default()))
        .collect();
    for edge in edges {
        let language = language(&edge.source_file);
        for endpoint in [&edge.source, &edge.target] {
            if let Some(usage) = usages.get_mut(endpoint.as_ref()) {
                usage.languages.extend(language);
            }
        }
        if SUPERTYPE_RELATIONS.contains(&edge.relation.as_ref())
            && let Some(usage) = usages.get_mut(edge.target.as_ref())
        {
            usage.as_supertype = true;
        }
    }
    usages
}

fn label_key(label: &str) -> String {
    label
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect()
}

struct Definitions<'c> {
    types: HashMap<String, Vec<&'c Node>>,
    functions: HashMap<String, Vec<&'c Node>>,
    packages: BTreeSet<&'c str>,
    reexports: HashMap<(&'c str, &'c str), BTreeSet<&'c str>>,
    crates: &'c Crates,
}

impl<'c> Definitions<'c> {
    fn new(corpus: &'c FileExtraction, crates: &'c Crates) -> Self {
        let mut types: HashMap<String, Vec<&Node>> = HashMap::new();
        let mut functions: HashMap<String, Vec<&Node>> = HashMap::new();
        for node in &corpus.nodes {
            let qualified = node.label.contains('.');
            if node.source_file.is_empty()
                || node.file_type != FileType::Code
                || qualified
                || node.is_package()
            {
                continue;
            }
            let index = if node.label.ends_with(')') {
                &mut functions
            } else {
                &mut types
            };
            index.entry(label_key(&node.label)).or_default().push(node);
        }
        let packages = crates.packages();
        Self {
            types,
            functions,
            reexports: reexports(&corpus.edges, crates, packages.len()),
            packages,
            crates,
        }
    }

    fn find(&self, stub: &Stub, usage: Option<&Usage>) -> Option<&'c Node> {
        let key = label_key(&stub.label);
        let types = self.in_stub_crate(stub, self.types.get(&key));
        if let Some(definition) = sole(&types).or_else(|| sole_declaration(&types)) {
            return Some(definition);
        }
        if usage.is_some_and(|usage| usage.as_supertype) {
            return None;
        }
        let functions = self.in_stub_crate(stub, self.functions.get(&key));
        sole(&functions).filter(|function| {
            let spoken = language(&function.source_file);
            usage.is_none_or(|usage| {
                usage.languages.is_empty()
                    || spoken.is_none_or(|language| usage.languages.contains(&language))
            })
        })
    }

    fn in_stub_crate(&self, stub: &Stub, candidates: Option<&Vec<&'c Node>>) -> Vec<&'c Node> {
        let candidates = candidates.cloned().unwrap_or_default();
        let Some(own) = self.crates.package(&stub.origin) else {
            return candidates;
        };
        let mut named: BTreeSet<&str> = stub
            .roots
            .iter()
            .map(|root| if root == "crate" { own } else { root })
            .filter(|root| self.packages.contains(root))
            .collect();
        if stub.roots.is_empty() {
            named.insert(own);
        }
        let keep = |crates: &BTreeSet<&str>| -> Vec<&'c Node> {
            candidates
                .iter()
                .copied()
                .filter(|node| {
                    self.crates
                        .package(&node.source_file)
                        .is_none_or(|package| crates.contains(package))
                })
                .collect()
        };
        let in_named = keep(&named);
        if in_named.len() == 1 {
            return in_named;
        }
        let reexported = named
            .iter()
            .filter_map(|root| self.reexports.get(&(*root, stub.label.as_str())))
            .flatten()
            .copied();
        let allowed: BTreeSet<&str> = reexported.chain(named.iter().copied()).collect();
        keep(&allowed)
    }
}

fn sole<'c>(candidates: &[&'c Node]) -> Option<&'c Node> {
    match candidates {
        [definition] => Some(definition),
        _ => None,
    }
}

fn sole_declaration<'c>(candidates: &[&'c Node]) -> Option<&'c Node> {
    let all_rust = candidates
        .iter()
        .all(|node| language(&node.source_file) == Some(Language::Rust));
    let mut declared = candidates
        .iter()
        .filter(|node| all_rust && node.rust_declaration_count.is_some());
    match (declared.next(), declared.next()) {
        (Some(definition), None) if definition.rust_declaration_count == Some(1) => {
            Some(definition)
        }
        _ => None,
    }
}

fn reexports<'c>(
    edges: &'c [Edge],
    crates: &'c Crates,
    rounds: usize,
) -> HashMap<(&'c str, &'c str), BTreeSet<&'c str>> {
    let mut reexports: HashMap<(&str, &str), BTreeSet<&str>> = HashMap::new();
    for edge in edges {
        if let Some(reexport) = edge
            .rust_use
            .as_ref()
            .and_then(|import| import.reexport.as_ref())
            && let Some(owner) = crates.package(&edge.source_file)
        {
            reexports
                .entry((owner, &reexport.label))
                .or_default()
                .insert(&reexport.root);
        }
    }
    for _ in 0..rounds {
        let deeper: Vec<((&str, &str), Vec<&str>)> = reexports
            .iter()
            .map(|(&(owner, label), roots)| {
                let further = roots
                    .iter()
                    .filter_map(|root| reexports.get(&(*root, label)))
                    .flatten()
                    .copied()
                    .collect();
                ((owner, label), further)
            })
            .collect();
        let mut changed = false;
        for (key, further) in deeper {
            let roots = reexports.entry(key).or_default();
            for root in further {
                changed |= roots.insert(root);
            }
        }
        if !changed {
            break;
        }
    }
    reexports
}
