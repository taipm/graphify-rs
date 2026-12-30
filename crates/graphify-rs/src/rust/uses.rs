// Ported from graphify/extractors/rust.py:219-268 and graphify/extractors/rust.py:1025-1106

use std::collections::HashSet;

use tree_sitter::Node;

use crate::ids::make_id;
use crate::rust::Extractor;
use crate::rust::syntax::{child_of_kind, children, field_text, line, named_children, text};
use crate::schema::{RustReexport, RustUse, RustUseKind, RustUsePath};

struct Binding {
    written: String,
    line: usize,
}

struct UseScope<'t> {
    modules: HashSet<&'t str>,
    reexports: bool,
}

impl<'t> Extractor<'t> {
    pub(super) fn use_declaration(&mut self, node: Node<'t>) {
        let Some(argument) = node.child_by_field_name("argument") else {
            return;
        };
        let siblings = node.parent().map(children).unwrap_or_default();
        let scope = UseScope {
            modules: siblings
                .into_iter()
                .filter(|sibling| sibling.kind() == "mod_item")
                .filter_map(|module| field_text(module, "name", self.source))
                .collect(),
            reexports: child_of_kind(node, "visibility_modifier")
                .is_some_and(|visibility| text(visibility, self.source).trim() == "pub"),
        };
        let raw = text(argument, self.source);
        if !matches!(argument.kind(), "use_list" | "scoped_use_list") {
            self.import(raw, line(node), RustUseKind::Plain, &scope);
            return;
        }
        let module = imported_name(raw);
        if !module.is_empty() {
            self.add_import(module, raw, None, line(node), RustUseKind::Group, &scope);
        }
        for binding in bindings(argument, self.source, "", "") {
            self.import(&binding.written, binding.line, RustUseKind::Binding, &scope);
        }
    }

    fn import(&mut self, raw: &str, line: usize, kind: RustUseKind, scope: &UseScope) {
        let path = use_path(raw);
        let written = path.as_ref().map_or(raw, |path| &path.written).to_owned();
        let name = imported_name(&written);
        if !name.is_empty() {
            self.add_import(name, &written, path, line, kind, scope);
        }
    }

    fn add_import(
        &mut self,
        name: &str,
        path: &str,
        module_path: Option<RustUsePath>,
        line: usize,
        kind: RustUseKind,
        scope: &UseScope,
    ) {
        let root = path.trim_start_matches([':', ' ']);
        let root = root.split("::").next().unwrap_or_default().trim();
        let bound = name.rsplit(" as ").next().unwrap_or(name).trim();
        let local_module = scope.modules.contains(leading_identifier(root))
            && !path.trim_start().starts_with("::");
        let local = matches!(root, "crate" | "self" | "super") || local_module;
        let recorded_root = if local { "crate" } else { root };
        self.use_roots
            .entry(bound.to_owned())
            .or_default()
            .insert(recorded_root.to_owned());

        let mut edge = self.edge(&self.file_id, &make_id(&[name]), "imports_from", line);
        edge.context = Some("import".to_owned());
        edge.rust_use_path = module_path;
        edge.rust_use = Some(RustUse {
            kind,
            local_name: local.then(|| {
                let original = name.split(" as ").next().unwrap_or(name);
                original.trim().to_owned()
            }),
            reexport: (!local && scope.reexports && is_identifier(bound)).then(|| RustReexport {
                label: bound.to_owned(),
                root: root.to_owned(),
            }),
        });
        self.edges.push(edge);
    }
}

pub fn is_identifier(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(char::is_numeric)
        && name.chars().all(|c| c.is_alphanumeric() || c == '_')
}

fn leading_identifier(path: &str) -> &str {
    let end = path.find(|c: char| !c.is_ascii_alphanumeric() && c != '_');
    end.map_or(path, |end| &path[..end])
}

fn imported_name(argument: &str) -> &str {
    let prefix = argument.split('{').next().unwrap_or_default();
    let prefix = prefix.trim_end_matches(':').trim_end_matches('*');
    let path = prefix.trim_end_matches(':');
    path.rsplit("::").next().unwrap_or(path).trim()
}

fn use_path(raw: &str) -> Option<RustUsePath> {
    let without_comments = strip_comments(raw);
    let written = without_comments.trim();
    let path = written.split(" as ").next().unwrap_or(written).trim();
    let mut segments: Vec<String> = path
        .trim_start_matches(':')
        .split("::")
        .map(str::trim)
        .filter(|segment| !segment.is_empty())
        .map(str::to_owned)
        .collect();
    if segments.last().is_some_and(|segment| segment == "*") {
        segments.pop();
    }
    Some(RustUsePath {
        root: segments.first()?.clone(),
        absolute: path.starts_with("::"),
        written: written.to_owned(),
        segments,
    })
}

fn strip_comments(raw: &str) -> String {
    let mut kept = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(start) = rest.find('/') {
        let comment = &rest[start..];
        let end = if comment.starts_with("//") {
            Some(comment.find('\n').unwrap_or(comment.len()))
        } else if comment.starts_with("/*") {
            comment
                .get(2..)
                .and_then(|body| body.find("*/"))
                .map(|end| end + 4)
        } else {
            None
        };
        kept.push_str(&rest[..start]);
        kept.push(if end.is_some() { ' ' } else { '/' });
        rest = &comment[end.unwrap_or(1)..];
    }
    kept.push_str(rest);
    kept
}

fn bindings(node: Node, source: &str, prefix: &str, module: &str) -> Vec<Binding> {
    let line = line(node);
    let (path, alias) = match node.kind() {
        "use_list" => {
            return named_children(node)
                .into_iter()
                .flat_map(|child| bindings(child, source, prefix, module))
                .collect();
        }
        "scoped_use_list" => {
            let Some(group) = node.child_by_field_name("list") else {
                return Vec::new();
            };
            let lead = source.get(node.start_byte()..group.start_byte());
            let lead = format!("{prefix}{}", lead.unwrap_or_default());
            let module = field_text(node, "path", source)
                .map(|path| format!("{prefix}{path}"))
                .unwrap_or_default();
            return bindings(group, source, &lead, &module);
        }
        "use_as_clause" => {
            let Some(path) = node.child_by_field_name("path") else {
                return Vec::new();
            };
            let alias = source.get(path.end_byte()..node.end_byte());
            (path, alias.unwrap_or_default())
        }
        _ => (node, ""),
    };
    let written = match path.kind() {
        "self" if !module.is_empty() => format!("{module}{alias}"),
        "use_wildcard" | "identifier" | "scoped_identifier" | "crate" | "self" | "super" => {
            format!("{prefix}{}{alias}", text(path, source))
        }
        _ => return Vec::new(),
    };
    vec![Binding { written, line }]
}
