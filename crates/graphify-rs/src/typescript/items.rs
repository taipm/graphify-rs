// Ported from graphify/extractors/engine.py:12263-12456 and graphify/extractors/engine.py:14090-14308
use tree_sitter::Node;

use crate::ids::{DeclKind, make_id, normalize_id};
use crate::syntax::{children, field_text, line, named_children, text};
use crate::typescript::Extractor;

const CLASS_TYPES: [&str; 5] = [
    "class_declaration",
    "abstract_class_declaration",
    "interface_declaration",
    "enum_declaration",
    "type_alias_declaration",
];
const FUNCTION_TYPES: [&str; 5] = [
    "function_declaration",
    "generator_function_declaration",
    "method_definition",
    "method_signature",
    "abstract_method_signature",
];
const FUNCTION_VALUES: [&str; 4] = [
    "arrow_function",
    "function_expression",
    "function",
    "generator_function",
];

impl<'t> Extractor<'t> {
    pub(super) fn walk(&mut self, node: Node<'t>, parent_class: Option<&str>) {
        match node.kind() {
            "import_statement" => crate::typescript::imports::extract(self, node),
            "export_statement" => self.export(node, parent_class),
            kind if CLASS_TYPES.contains(&kind) => self.class_like(node, parent_class),
            kind if FUNCTION_TYPES.contains(&kind) => self.function(node, parent_class),
            "lexical_declaration" | "variable_declaration" => self.lexical(node, parent_class),
            "internal_module" | "module" if node.is_named() => self.namespace(node),
            "enum_body" => self.enum_members(node, parent_class),
            "public_field_definition" | "field_definition" => self.field_method(node, parent_class),
            "property_signature" => self.property_signature(node, parent_class),
            "expression_statement" => self.expression(node),
            _ => {
                for child in children(node) {
                    self.walk(child, parent_class);
                }
            }
        }
    }

    fn export(&mut self, node: Node<'t>, parent_class: Option<&str>) {
        crate::typescript::imports::extract(self, node);
        if let Some(declaration) = node.child_by_field_name("declaration") {
            self.walk(declaration, parent_class);
        } else if let Some(value) = node.child_by_field_name("value") {
            self.walk(value, parent_class);
        }
    }

    fn class_like(&mut self, node: Node<'t>, parent_class: Option<&str>) {
        let Some(name) = field_text(node, "name", self.source) else {
            return;
        };
        if normalize_id(name).is_empty() {
            return;
        }
        let line = line(node);
        let written = match parent_class {
            Some(parent) => make_id(&[parent, name]),
            None => self.top_id(name),
        };
        let id = self.declare(&written, name, DeclKind::Type);
        self.add_node(&id, name, line, true, true);
        if let Some(slot) = self.node_mut(&id) {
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
        if node.kind() == "type_alias_declaration" {
            self.alias_methods(node, &id);
            return;
        }
        if let Some(body) = node.child_by_field_name("body") {
            if node.kind() == "enum_declaration" {
                self.enum_members(body, Some(&id));
            }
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
        let id = if let Some(parent) = parent_class {
            let written = self.member_id(node, parent, name);
            let id = self.declare(&written, name, DeclKind::Fn);
            self.add_node(&id, &format!(".{name}()"), line, true, false);
            self.add_edge(parent, &id, "method", line, None);
            self.methods
                .entry((parent.to_owned(), name.to_owned()))
                .or_insert(id.clone());
            id
        } else {
            let written = make_id(&[&self.stem, name]);
            let id = self.declare(&written, name, DeclKind::Fn);
            self.add_node(&id, &format!("{name}()"), line, true, false);
            self.add_edge(&self.file_id.clone(), &id, "contains", line, None);
            self.free.insert(name.to_owned(), id.clone());
            id
        };
        if let Some(body) = node.child_by_field_name("body") {
            self.nested(body, &id);
            self.bodies.push((id, body));
        }
    }

    fn lexical(&mut self, node: Node<'t>, parent_class: Option<&str>) {
        if parent_class.is_none() && !self.namespace.is_empty() {
            self.namespace_exports(node);
            self.require_imports(node);
            return;
        }
        if parent_class.is_some() || !module_level(node) {
            self.require_imports(node);
            for child in children(node) {
                self.walk(child, parent_class);
            }
            return;
        }
        self.require_imports(node);
        let exported = node
            .parent()
            .is_some_and(|parent| parent.kind() == "export_statement");
        for child in children(node) {
            if child.kind() != "variable_declarator" {
                continue;
            }
            let Some(name_node) = child.child_by_field_name("name") else {
                continue;
            };
            if name_node.kind() == "object_pattern" {
                self.destructured(child, name_node);
                continue;
            }
            if name_node.kind() != "identifier" {
                continue;
            }
            let name = text(name_node, self.source);
            if normalize_id(name).is_empty() {
                continue;
            }
            let value = child.child_by_field_name("value").map(unwrap_value);
            let line = line(child);
            if value.is_some_and(|value| FUNCTION_VALUES.contains(&value.kind())) {
                let written = make_id(&[&self.stem, name]);
                let id = self.declare(&written, name, DeclKind::Fn);
                self.add_node(&id, &format!("{name}()"), line, true, false);
                self.add_edge(&self.file_id.clone(), &id, "contains", line, None);
                self.free.insert(name.to_owned(), id.clone());
                if let Some(body) = value.and_then(|value| value.child_by_field_name("body")) {
                    self.nested(body, &id);
                    self.bodies.push((id, body));
                }
            } else if exported
                || value.is_some_and(|value| {
                    matches!(
                        value.kind(),
                        "object" | "array" | "call_expression" | "new_expression"
                    )
                })
            {
                let written = make_id(&[&self.stem, name]);
                let id = self.declare(&written, name, DeclKind::Var);
                self.add_node(&id, name, line, false, false);
                self.add_edge(&self.file_id.clone(), &id, "contains", line, None);
                self.free.insert(name.to_owned(), id);
            }
        }
    }

    fn namespace_exports(&mut self, node: Node<'t>) {
        let exported = node
            .parent()
            .is_some_and(|parent| parent.kind() == "export_statement");
        if !exported {
            return;
        }
        for child in children(node) {
            if child.kind() != "variable_declarator" {
                continue;
            }
            let Some(name_node) = child.child_by_field_name("name") else {
                continue;
            };
            if name_node.kind() != "identifier" {
                continue;
            }
            let name = text(name_node, self.source);
            if normalize_id(name).is_empty() {
                continue;
            }
            let written = make_id(&[&self.stem, name]);
            let id = self.declare(&written, name, crate::ids::DeclKind::Var);
            self.add_node(&id, name, line(child), false, false);
            self.free.insert(name.to_owned(), id);
        }
    }

    fn namespace(&mut self, node: Node<'t>) {
        let name = field_text(node, "name", self.source).or_else(|| {
            named_children(node)
                .into_iter()
                .find(|child| matches!(child.kind(), "identifier" | "nested_identifier" | "string"))
                .map(|child| text(child, self.source).trim_matches(['"', '\'']))
        });
        let Some(name) = name.filter(|name| !normalize_id(name).is_empty()) else {
            return;
        };
        let line = line(node);
        let written = self.top_id(name);
        let id = self.declare(&written, name, DeclKind::Ns);
        self.add_node(&id, name, line, false, false);
        self.add_edge(&self.file_id.clone(), &id, "contains", line, None);
        self.namespace.push(name.to_owned());
        if let Some(body) = node.child_by_field_name("body").or_else(|| {
            children(node)
                .into_iter()
                .find(|child| child.kind() == "statement_block")
        }) {
            for child in children(body) {
                self.walk(child, None);
            }
        }
        self.namespace.pop();
    }

    fn enum_members(&mut self, node: Node<'t>, parent_class: Option<&str>) {
        let Some(parent) = parent_class else {
            return;
        };
        for child in named_children(node) {
            let name = if child.kind() == "property_identifier" {
                text(child, self.source).to_owned()
            } else if child.kind() == "enum_assignment" {
                child
                    .child_by_field_name("name")
                    .map(|name| {
                        text(name, self.source)
                            .trim_matches(['"', '\'', '`'])
                            .to_owned()
                    })
                    .unwrap_or_default()
            } else {
                continue;
            };
            if name.is_empty() {
                continue;
            }
            let id = make_id(&[parent, &name]);
            if !self.seen.contains(&id) {
                self.add_node(&id, &name, line(child), false, false);
                self.add_edge(parent, &id, "case_of", line(child), None);
            }
        }
    }

    fn field_method(&mut self, node: Node<'t>, parent_class: Option<&str>) {
        let Some(parent) = parent_class else {
            return;
        };
        let Some(name_node) = node
            .child_by_field_name("name")
            .or_else(|| node.child_by_field_name("property"))
        else {
            return;
        };
        let Some(value) = node.child_by_field_name("value") else {
            return;
        };
        if !FUNCTION_VALUES.contains(&value.kind()) {
            return;
        }
        let name = text(name_node, self.source);
        let line = line(node);
        let id = self.member_id(node, parent, name);
        self.add_node(&id, &format!(".{name}()"), line, true, false);
        self.add_edge(parent, &id, "method", line, None);
        self.methods
            .entry((parent.to_owned(), name.to_owned()))
            .or_insert(id.clone());
        if let Some(body) = value.child_by_field_name("body") {
            self.bodies.push((id, body));
        }
    }

    fn member_id(&self, node: Node<'t>, parent: &str, name: &str) -> String {
        let plain = make_id(&[parent, name]);
        let Some(body) = node.parent() else {
            return plain;
        };
        let mut names = std::collections::BTreeSet::new();
        for child in children(body) {
            if !matches!(
                child.kind(),
                "method_definition" | "method_signature" | "abstract_method_signature"
            ) {
                continue;
            }
            if let Some(name_node) = child.child_by_field_name("name") {
                let other = text(name_node, self.source);
                if make_id(&[parent, other]) == plain {
                    names.insert(other.to_owned());
                }
            }
        }
        if names.len() < 2 {
            return plain;
        }
        let public: Vec<&String> = names
            .iter()
            .filter(|item| !item.starts_with(['_', '$', '#']))
            .collect();
        if public.len() == 1 && public[0] == name {
            return plain;
        }
        make_id(&[&plain, &sha1_6(name)])
    }

    fn alias_methods(&mut self, node: Node<'t>, owner: &str) {
        let Some(value) = node.child_by_field_name("value") else {
            return;
        };
        if value.kind() != "object_type" {
            return;
        }
        for member in named_children(value) {
            if member.kind() != "method_signature" && member.kind() != "property_signature" {
                continue;
            }
            let Some(name_node) = member.child_by_field_name("name") else {
                continue;
            };
            let name = text(name_node, self.source);
            if normalize_id(name).is_empty() {
                continue;
            }
            if member.kind() == "property_signature"
                && !crate::typescript::props::function_property(member, self.source)
                && !crate::typescript::props::indexed_callable(member, self.source)
            {
                continue;
            }
            let line = line(member);
            let id = make_id(&[owner, name]);
            self.add_node(&id, &format!(".{name}()"), line, true, false);
            if let Some(slot) = self.node_mut(&id) {
                let mut metadata = serde_json::Map::new();
                metadata.insert(
                    "kind".to_owned(),
                    serde_json::Value::String("type_alias_method".to_owned()),
                );
                slot.metadata = Some(metadata);
            }
            self.add_edge(owner, &id, "method", line, None);
        }
    }

    fn property_signature(&mut self, node: Node<'t>, parent_class: Option<&str>) {
        let Some(parent) = parent_class else {
            return;
        };
        let Some(name_node) = node.child_by_field_name("name") else {
            return;
        };
        let name = text(name_node, self.source);
        if normalize_id(name).is_empty() {
            return;
        }
        if !crate::typescript::props::indexed_callable(node, self.source) {
            return;
        }
        let line = line(node);
        let id = make_id(&[parent, name]);
        self.add_node(&id, &format!(".{name}()"), line, true, false);
        self.add_edge(parent, &id, "method", line, None);
        self.methods
            .entry((parent.to_owned(), name.to_owned()))
            .or_insert(id);
    }

    fn expression(&mut self, node: Node<'t>) {
        self.commonjs_export(node);
        self.require_imports(node);
        for child in children(node) {
            self.walk(child, None);
        }
    }

    fn require_imports(&mut self, node: Node<'t>) {
        crate::syntax::walk_below(node, |child| {
            if child.kind() == "call_expression"
                && let Some(function) = child.child_by_field_name("function")
                && text(function, self.source) == "require"
                && let Some(args) = child.child_by_field_name("arguments")
                && let Some(first) = named_children(args).into_iter().next()
                && first.kind() == "string"
            {
                let raw = text(first, self.source)
                    .trim_matches(|c| c == '\'' || c == '"' || c == '`')
                    .to_owned();
                let line = line(child);
                let resolved =
                    crate::typescript::paths::resolve_specifier(self.root, self.path, &raw);
                let target = resolved
                    .as_deref()
                    .map(|path| make_id(&[&crate::ids::file_stem(path)]))
                    .unwrap_or_else(|| crate::typescript::paths::external_id(&raw));
                self.edges.push(crate::schema::Edge {
                    source: self.file_id.clone(),
                    target: target.clone(),
                    relation: "imports_from".to_owned(),
                    context: Some("import".to_owned()),
                    source_file: self.path.to_owned(),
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
                    let stem = crate::ids::file_stem(path);
                    for prop in named_children(name) {
                        if prop.kind() == "shorthand_property_identifier_pattern" {
                            let sym = text(prop, self.source);
                            self.edges.push(crate::schema::Edge {
                                source: self.file_id.clone(),
                                target: make_id(&[&stem, sym]),
                                relation: "imports".to_owned(),
                                context: Some("import".to_owned()),
                                source_file: self.path.to_owned(),
                                source_location: Some(format!("L{line}")),
                                weight: Some(1.0),
                                ..crate::schema::Edge::default()
                            });
                        }
                    }
                }
            }
            true
        });
    }
}

fn sha1_6(name: &str) -> String {
    use sha1::{Digest, Sha1};
    Sha1::digest(name.as_bytes())
        .iter()
        .take(3)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn module_level(node: Node) -> bool {
    node.parent().is_some_and(|parent| {
        parent.kind() == "program"
            || (parent.kind() == "export_statement"
                && parent
                    .parent()
                    .is_some_and(|grand| grand.kind() == "program"))
    })
}

fn unwrap_value(mut node: Node) -> Node {
    while matches!(node.kind(), "as_expression" | "satisfies_expression") {
        let Some(inner) = named_children(node).into_iter().next() else {
            break;
        };
        node = inner;
    }
    node
}
