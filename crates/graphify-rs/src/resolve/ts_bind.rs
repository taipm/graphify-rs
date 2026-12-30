// Ported from graphify/extractors/resolution.py:2896-2940 and graphify/extractors/resolution.py:3380-3463

use std::collections::HashMap;
use std::path::Path;

use rayon::prelude::*;

use crate::resolve::ts_imports::{js_files, lookup_export_ci};
use crate::resolve::ts_parse::{module_of, parse};
use crate::schema::FileExtraction;
use crate::typescript::paths::resolve_specifier;

pub(super) fn retarget_named_imports(
    root: &Path,
    corpus: &mut FileExtraction,
    symbols: &HashMap<(String, String), String>,
) {
    let files = js_files(corpus);
    let mut extra = Vec::new();
    let mut stale = Vec::new();
    type Spec = (String, String, String, String, bool);
    let generation = crate::resolve::ts_parse::generation();
    let specs_by_file: Vec<Vec<Spec>> = files
        .par_iter()
        .map(|path| {
            crate::resolve::ts_parse::enter(generation);
            let Some(source) = crate::resolve::ts_parse::read_source(root, path) else {
                return Vec::new();
            };
            let Some(tree) = parse(path, &source) else {
                return Vec::new();
            };
            let mut specs = Vec::new();
            collect_specs(tree.root_node(), &source, root, path, &mut specs);
            specs
        })
        .collect();
    let labels: HashMap<&str, &str> = corpus
        .nodes
        .iter()
        .map(|node| (node.id.as_ref(), node.label.trim_end_matches("()")))
        .collect();
    let lookup = crate::resolve::ts_lookup::snapshot(corpus, symbols);
    let index = crate::resolve::ts_resolve_index::current(corpus);
    for relation_pass in ["re_exports", "imports"] {
        for (path, specs) in files.iter().zip(specs_by_file.iter()) {
            let file_id = crate::ids::make_id(&[&crate::ids::file_stem(path)]);
            for (line, relation, module, name, type_only) in specs {
                if relation != relation_pass {
                    continue;
                }
                let provisional = crate::ids::make_id(&[&crate::ids::file_stem(module), name]);
                let target =
                    lookup_export_ci(symbols, lookup.as_ref(), index.as_ref(), module, name)
                        .unwrap_or_else(|| provisional.clone());
                stale.push((
                    path.clone(),
                    relation.clone(),
                    provisional,
                    name.clone(),
                    line.clone(),
                ));
                let context = if relation == "re_exports" {
                    "re-export"
                } else {
                    "import"
                };
                extra.push(crate::schema::Edge {
                    source: file_id.clone().into(),
                    target: target.into(),
                    relation: relation.clone().into(),
                    context: Some(context.to_owned()),
                    type_only: *type_only,
                    source_file: path.clone().into(),
                    source_location: Some(line.clone()),
                    weight: Some(1.0),
                    ..crate::schema::Edge::default()
                });
            }
        }
        let named_lines: std::collections::HashSet<(String, String)> = extra
            .iter()
            .map(|edge| {
                (
                    edge.source_file.to_string(),
                    edge.source_location.clone().unwrap_or_default(),
                )
            })
            .collect();
        let stale_names: std::collections::HashSet<(String, String, String)> = stale
            .iter()
            .map(|(file, _, _, name, spec_line)| (file.clone(), spec_line.clone(), name.clone()))
            .collect();
        corpus.edges.retain(|edge| {
            if edge.relation != relation_pass.into() || edge.context.as_deref() == Some("export") {
                return true;
            }
            if relation_pass == "re_exports" {
                return false;
            }
            let line = edge.source_location.as_deref().unwrap_or("");
            if !named_lines.contains(&(edge.source_file.to_string(), line.to_owned())) {
                return true;
            }
            let Some(label) = labels.get(edge.target.as_ref()) else {
                return false;
            };
            if label.ends_with(".ts")
                || label.ends_with(".tsx")
                || label.ends_with(".js")
                || label.ends_with(".jsx")
                || label.ends_with(".mts")
                || label.ends_with(".cts")
                || label.ends_with(".mjs")
                || label.ends_with(".cjs")
            {
                return false;
            }
            !stale_names.contains(&(
                edge.source_file.to_string(),
                line.to_owned(),
                (*label).to_owned(),
            ))
        });
        stale.clear();
        corpus.edges.append(&mut extra);
    }
}

fn collect_specs(
    node: tree_sitter::Node,
    source: &str,
    root: &Path,
    path: &str,
    specs: &mut Vec<(String, String, String, String, bool)>,
) {
    let reexport = node.kind() == "export_statement";
    if node.kind() == "import_statement" || reexport {
        if let Some(raw) = module_of(node, source)
            && let Some(module) = resolve_specifier(root, path, &raw)
        {
            let line = format!("L{}", crate::syntax::line(node));
            let relation = if reexport { "re_exports" } else { "imports" };
            let type_only = crate::syntax::children(node)
                .into_iter()
                .any(|child| child.kind() == "type" && !child.is_named());
            for name in specifier_names(node, source, reexport) {
                specs.push((
                    line.clone(),
                    relation.to_owned(),
                    module.clone(),
                    name,
                    type_only,
                ));
            }
        }
        return;
    }
    for child in crate::syntax::children(node) {
        collect_specs(child, source, root, path, specs);
    }
}

fn specifier_names(node: tree_sitter::Node, source: &str, reexport: bool) -> Vec<String> {
    let spec = if reexport {
        "export_specifier"
    } else {
        "import_specifier"
    };
    let mut names = Vec::new();
    let mut stack = vec![node];
    while let Some(current) = stack.pop() {
        for child in crate::syntax::children(current) {
            if child.kind() == spec
                && let Some(name) = child.child_by_field_name("name")
            {
                let imported = crate::syntax::text(name, source);
                if imported != "default" {
                    names.push(imported.to_owned());
                }
            } else {
                stack.push(child);
            }
        }
    }
    names
}
