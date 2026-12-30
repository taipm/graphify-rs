// Ported from graphify/extractors/engine.py:9103-9145

use tree_sitter::Node;

use crate::ids::make_id;
use crate::syntax::{line, named_children, text};
use crate::typescript::Extractor;

pub fn imports(file: &mut Extractor, node: Node) {
    crate::syntax::walk_below(node, |child| {
        if child.kind() == "call_expression"
            && let Some(function) = child.child_by_field_name("function")
            && text(function, file.source) == "require"
            && let Some(args) = child.child_by_field_name("arguments")
            && let Some(first) = named_children(args).into_iter().next()
            && first.kind() == "string"
        {
            let raw = text(first, file.source)
                .trim_matches(|c| c == '\'' || c == '"' || c == '`')
                .to_owned();
            let line = line(child);
            let resolved = crate::typescript::paths::resolve_specifier(file.root, file.path, &raw);
            let target = resolved
                .as_deref()
                .map(|path| make_id(&[&crate::ids::file_stem(path)]))
                .unwrap_or_else(|| crate::typescript::paths::external_id(&raw));
            file.edges.push(crate::schema::Edge {
                source: file.file_id.clone().into(),
                target: target.clone().into(),
                relation: "imports_from".to_owned().into(),
                context: Some("import".to_owned()),
                source_file: file.path.to_owned().into(),
                source_location: Some(format!("L{line}")),
                weight: Some(1.0),
                ..crate::schema::Edge::default()
            });
            if let Some(path) = resolved.as_deref()
                && let Some(parent) = child.parent()
                && parent.kind() == "variable_declarator"
                && let Some(name) = parent.child_by_field_name("name")
                && name.kind() == "object_pattern"
            {
                bind_pattern(file, name, path, line);
            }
        }
        true
    });
}

fn bind_pattern(file: &mut Extractor, name: Node, path: &str, line: usize) {
    let stem = crate::ids::file_stem(path);
    for prop in named_children(name) {
        let (sym, local) = if prop.kind() == "shorthand_property_identifier_pattern" {
            let sym = text(prop, file.source);
            (sym, sym)
        } else if prop.kind() == "pair_pattern" {
            let Some(key) = prop.child_by_field_name("key") else {
                continue;
            };
            let Some(value) = prop.child_by_field_name("value") else {
                continue;
            };
            if value.kind() != "identifier" {
                continue;
            }
            (text(key, file.source), text(value, file.source))
        } else {
            continue;
        };
        if local != sym {
            file.import_aliases.insert(local.to_owned(), sym.to_owned());
        }
        file.edges.push(crate::schema::Edge {
            source: file.file_id.clone().into(),
            target: make_id(&[&stem, sym]).into(),
            relation: "imports".to_owned().into(),
            context: Some("import".to_owned()),
            source_file: file.path.to_owned().into(),
            source_location: Some(format!("L{line}")),
            weight: Some(1.0),
            ..crate::schema::Edge::default()
        });
    }
}
