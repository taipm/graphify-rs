// Ported from graphify/extractors/engine.py:12264-12488, graphify/extractors/engine.py:14028-14368
// and graphify/extractors/engine.py:8543-8610 and graphify/extractors/engine.py:15054-15128

use tree_sitter::Node;

use crate::ids::{DeclKind, make_id, normalize_id};
use crate::python::Extractor;
use crate::python::definitions::{
    decorator_name, fixture_parameters, fixture_type, is_fixture, is_overload, is_property,
    is_test_module, undecorated,
};
use crate::python::ids::salted;
use crate::python::names::DECORATOR_NOISE;
use crate::python::types::{Role, collect_type_refs, type_parameters_in_scope};
use crate::python::typing::local_types;
use crate::syntax::{children, field_text, line, named_children, text};

const ACCESSOR_SUFFIXES: [&str; 3] = [".setter", ".getter", ".deleter"];

impl<'t> Extractor<'t> {
    pub(super) fn walk(&mut self, node: Node<'t>, parent_class: Option<&str>) {
        let node = if node.kind() == "decorated_definition" {
            self.decorators(node, parent_class);
            undecorated(node)
        } else {
            node
        };
        match node.kind() {
            "import_statement" | "import_from_statement" => {
                let edges = crate::python::imports::extract(
                    node,
                    self.source,
                    &self.file_id,
                    self.path,
                    self.root,
                    &self.current,
                );
                self.note_aliases(&edges);
                self.edges.extend(edges);
            }
            "class_definition" => self.class(node, parent_class),
            "function_definition" => self.function(node, parent_class),
            "type_alias_statement"
                if parent_class.is_none() && node.parent() == Some(self.tree_root) =>
            {
                self.alias(node);
            }
            _ => {
                for child in children(node) {
                    self.walk(child, None);
                }
            }
        }
    }

    fn class(&mut self, node: Node<'t>, parent_class: Option<&str>) {
        let Some(name) = field_text(node, "name", self.source) else {
            return;
        };
        if normalize_id(name).is_empty() {
            return;
        }
        let line = line(node);
        let written = match parent_class {
            Some(parent) => make_id(&[parent, name]),
            None => salted(&make_id(&[&self.stem, name]), name, &self.collisions),
        };
        let id = self
            .registry
            .resolve(&written, name, DeclKind::Type, &self.seen);
        self.add_node(&id, name, line);
        if let Some(slot) = self.node_mut(&id) {
            slot.callable = true;
            slot.callable_class = true;
            let mut metadata = serde_json::Map::new();
            metadata.insert(
                "type_path".to_owned(),
                serde_json::Value::String(name.to_owned()),
            );
            slot.metadata = Some(metadata);
        }
        self.classes.insert(name.to_owned(), id.clone());
        if let Some(parent) = parent_class {
            self.add_edge(parent, &id, "contains", line, None);
        } else {
            self.add_edge(&self.file_id.clone(), &id, "contains", line, None);
        }
        if let Some(bases) = node.child_by_field_name("superclasses") {
            for arg in children(bases) {
                if let Some(base) = base_name(arg, self.source) {
                    let target = self.named(base, line);
                    self.add_edge(&id, &target, "inherits", line, None);
                }
            }
        }
        if let Some(body) = node.child_by_field_name("body") {
            for child in children(body) {
                self.walk(child, Some(&id));
            }
        }
    }

    fn function(&mut self, node: Node<'t>, parent_class: Option<&str>) {
        let Some(name) = field_text(node, "name", self.source) else {
            return;
        };
        if normalize_id(name).is_empty() {
            return;
        }
        let line = line(node);
        let overload = is_overload(node, self.source);
        let id = if let Some(parent) = parent_class {
            let written = salted(&make_id(&[parent, name]), name, &self.collisions);
            let id = self
                .registry
                .resolve(&written, name, DeclKind::Fn, &self.seen);
            self.add_function_node(&id, &format!(".{name}()"), line, overload);
            self.add_edge(parent, &id, "method", line, None);
            self.methods
                .entry((parent.to_owned(), name.to_owned()))
                .or_insert(id.clone());
            id
        } else {
            let written = salted(&make_id(&[&self.stem, name]), name, &self.collisions);
            let id = self
                .registry
                .resolve(&written, name, DeclKind::Fn, &self.seen);
            self.add_function_node(&id, &format!("{name}()"), line, overload);
            self.add_edge(&self.file_id.clone(), &id, "contains", line, None);
            self.free.insert(name.to_owned(), id.clone());
            id
        };
        self.callables.insert(id.clone());
        let property = is_property(node, self.source);
        let fixture = (is_fixture(node, self.source) && is_test_module(self.path)).then(|| {
            let locals = local_types(node, self.source);
            let _ = fixture_parameters(node, self.source);
            match fixture_type(node, self.source, &locals) {
                crate::python::facts::Fixture::Typed(class) => class,
                crate::python::facts::Fixture::Untyped => "?".to_owned(),
            }
        });
        if let Some(slot) = self.node_mut(&id) {
            if property {
                slot.metadata
                    .get_or_insert_with(serde_json::Map::new)
                    .insert("_py_property".to_owned(), serde_json::Value::Bool(true));
            }
            if let Some(value) = fixture {
                slot.metadata
                    .get_or_insert_with(serde_json::Map::new)
                    .insert("_py_fixture".to_owned(), serde_json::Value::String(value));
            }
        }
        self.annotate(node, &id, line);
        if let Some(body) = node.child_by_field_name("body") {
            self.nested(body, &id);
            self.bodies.push((id, body));
        }
    }

    fn nested(&mut self, container: Node<'t>, parent: &str) {
        for child in children(container) {
            let target = undecorated(child);
            if target.kind() == "function_definition" {
                let Some(name) = field_text(target, "name", self.source) else {
                    continue;
                };
                if normalize_id(name).is_empty() {
                    continue;
                }
                let line = line(target);
                let id = make_id(&[parent, name]);
                self.add_function_node(
                    &id,
                    &format!("{name}()"),
                    line,
                    is_overload(target, self.source),
                );
                self.add_edge(parent, &id, "contains", line, None);
                self.callables.insert(id.clone());
                self.lexical
                    .entry(parent.to_owned())
                    .or_default()
                    .insert(name.to_owned(), id.clone());
                self.scope_parents.insert(id.clone(), parent.to_owned());
                if let Some(body) = target.child_by_field_name("body") {
                    self.nested(body, &id);
                    self.bodies.push((id, body));
                }
            } else if matches!(target.kind(), "import_statement" | "import_from_statement") {
                let edges = crate::python::imports::extract(
                    target,
                    self.source,
                    &self.file_id,
                    self.path,
                    self.root,
                    &self.current,
                );
                self.note_aliases(&edges);
                self.edges.extend(edges.into_iter().filter_map(|mut edge| {
                    edge.python_import
                        .as_ref()
                        .is_some_and(|import| import.target_file.is_some())
                        .then(|| {
                            edge.python_body_import = true;
                            edge
                        })
                }));
            } else {
                self.nested(child, parent);
            }
        }
    }

    fn decorators(&mut self, node: Node<'t>, parent_class: Option<&str>) {
        let inner = undecorated(node);
        let Some(name) = field_text(inner, "name", self.source) else {
            return;
        };
        if normalize_id(name).is_empty() {
            return;
        }
        let owner = if inner.kind() == "class_definition" {
            match parent_class {
                Some(parent) => make_id(&[parent, name]),
                None => salted(&make_id(&[&self.stem, name]), name, &self.collisions),
            }
        } else if let Some(parent) = parent_class {
            salted(&make_id(&[parent, name]), name, &self.collisions)
        } else {
            salted(&make_id(&[&self.stem, name]), name, &self.collisions)
        };
        for child in children(node) {
            if child.kind() != "decorator" {
                continue;
            }
            let written = child
                .named_child(0)
                .map(|expr| text(expr, self.source))
                .unwrap_or_default();
            if ACCESSOR_SUFFIXES
                .iter()
                .any(|suffix| written.ends_with(suffix))
            {
                continue;
            }
            let Some(deco) = decorator_name(child, self.source) else {
                continue;
            };
            if DECORATOR_NOISE.contains(&deco) {
                continue;
            }
            let deco_line = line(child);
            let target = self.named(deco, deco_line);
            if target != owner {
                self.add_edge(&owner, &target, "references", deco_line, Some("decorator"));
            }
        }
    }

    fn annotate(&mut self, node: Node<'t>, owner: &str, line: usize) {
        let parameters = type_parameters_in_scope(node, self.source);
        if let Some(params) = node.child_by_field_name("parameters") {
            for parameter in named_children(params) {
                if let Some(annotation) = parameter.child_by_field_name("type") {
                    for (written, role) in collect_type_refs(annotation, self.source, &parameters) {
                        let context = if role == Role::GenericArgument {
                            "generic_arg"
                        } else {
                            "parameter_type"
                        };
                        let resolved = self.annotations.resolve(written);
                        let target = if let Some(qualifier) = resolved.qualifier
                            && let Some(module) = self.annotations.module_of(qualifier)
                        {
                            self.qualified(resolved.name, &module)
                        } else {
                            self.named(resolved.name, line)
                        };
                        if target != owner {
                            self.add_edge(owner, &target, "references", line, Some(context));
                        }
                    }
                }
            }
        }
        if let Some(annotation) = node.child_by_field_name("return_type") {
            for (written, role) in collect_type_refs(annotation, self.source, &parameters) {
                let context = if role == Role::GenericArgument {
                    "generic_arg"
                } else {
                    "return_type"
                };
                let resolved = self.annotations.resolve(written);
                let target = if let Some(qualifier) = resolved.qualifier
                    && let Some(module) = self.annotations.module_of(qualifier)
                {
                    self.qualified(resolved.name, &module)
                } else {
                    self.named(resolved.name, line)
                };
                if target != owner {
                    self.add_edge(owner, &target, "references", line, Some(context));
                }
            }
        }
    }

    fn alias(&mut self, node: Node<'t>) {
        let Some(left) = node.child_by_field_name("left") else {
            return;
        };
        let name = text(left, self.source)
            .split('[')
            .next()
            .unwrap_or_default()
            .trim();
        if name.is_empty() {
            return;
        }
        let line = line(node);
        let id = salted(&make_id(&[&self.stem, name]), name, &self.collisions);
        self.add_node(&id, name, line);
        self.add_edge(&self.file_id.clone(), &id, "contains", line, None);
    }
}

fn base_name<'t>(arg: Node<'t>, source: &'t str) -> Option<&'t str> {
    let arg = if arg.kind() == "subscript" {
        arg.child_by_field_name("value")?
    } else {
        arg
    };
    (arg.kind() == "identifier").then(|| text(arg, source))
}
