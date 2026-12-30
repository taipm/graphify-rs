// Ported from graphify/extractors/engine.py:12264-13270, graphify/extractors/engine.py:14028-14310
// and graphify/extractors/engine.py:8440-8600 and graphify/extractors/engine.py:8998-9160
// and graphify/extractors/engine.py:9226-9268

use tree_sitter::Node;

use crate::ids::{DeclKind, make_id, normalize_id};
use crate::syntax::{children, field_text, line, named_children, text};
use crate::typescript::Extractor;
use crate::typescript::imports;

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
            "import_statement" => {
                let emit = imports::extract(node, self.source, &self.file_id, self.path, self.root);
                self.take_imports(emit);
            }
            "export_statement" => self.export_statement(node, parent_class),
            kind if CLASS_TYPES.contains(&kind) => self.class_like(node, parent_class),
            kind if FUNCTION_TYPES.contains(&kind) => self.function(node, parent_class),
            "lexical_declaration" | "variable_declaration" => {
                self.lexical(node, parent_class);
            }
            "enum_assignment" | "property_identifier"
                if parent_class.is_some()
                    && node
                        .parent()
                        .is_some_and(|parent| parent.kind() == "enum_body") =>
            {
                self.enum_member(node, parent_class);
            }
            "public_field_definition" | "field_definition" if parent_class.is_some() => {
                self.class_field(node, parent_class);
            }
            _ => {
                for child in children(node) {
                    self.walk(child, parent_class);
                }
            }
        }
    }

    fn export_statement(&mut self, node: Node<'t>, parent_class: Option<&str>) {
        if imports::has_from(node, self.source) {
            let emit = imports::extract(node, self.source, &self.file_id, self.path, self.root);
            self.take_imports(emit);
            return;
        }
        if children(node)
            .into_iter()
            .any(|child| child.kind() == "default")
            && let Some(name) = imports::default_export_name(node, self.source)
                .or_else(|| default_decl_name(node, self.source))
        {
            self.default_export = Some(name);
        }
        for child in children(node) {
            self.walk(child, parent_class);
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
            None => make_id(&[&self.stem, name]),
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
        self.class_names.insert(id.clone(), name.to_owned());
        if let Some(parent) = parent_class {
            self.add_edge(parent, &id, "contains", line, None);
        } else {
            self.add_edge(&self.file_id.clone(), &id, "contains", line, None);
        }
        self.heritage(node, &id);
        if node.kind() == "type_alias_declaration" {
            self.type_alias_methods(node, &id);
            return;
        }
        if let Some(body) = node.child_by_field_name("body") {
            for child in children(body) {
                self.walk(child, Some(&id));
            }
        }
    }

    fn heritage(&mut self, node: Node<'t>, class_id: &str) {
        for child in children(node) {
            if child.kind() == "class_heritage" {
                for clause in children(child) {
                    let relation = match clause.kind() {
                        "extends_clause" => "inherits",
                        "implements_clause" => "implements",
                        _ => continue,
                    };
                    for name in heritage_names(clause, self.source) {
                        let target = self.named_type(&name, line(clause));
                        self.add_edge(class_id, &target, relation, line(clause), None);
                    }
                }
            } else if child.kind() == "extends_type_clause" {
                for name in heritage_names(child, self.source) {
                    let target = self.named_type(&name, line(child));
                    self.add_edge(class_id, &target, "inherits", line(child), None);
                }
            }
        }
    }

    fn type_alias_methods(&mut self, node: Node<'t>, owner: &str) {
        let Some(value) = node.child_by_field_name("value") else {
            return;
        };
        if value.kind() != "object_type" {
            return;
        }
        for member in named_children(value) {
            if member.kind() != "method_signature" {
                continue;
            }
            let Some(name) = field_text(member, "name", self.source) else {
                continue;
            };
            if normalize_id(name).is_empty() {
                continue;
            }
            let id = make_id(&[owner, name]);
            let line = line(member);
            self.add_node(&id, &format!(".{name}()"), line);
            if let Some(slot) = self.node_mut(&id) {
                slot.callable = true;
            }
            self.add_edge(owner, &id, "method", line, None);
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
        let id = if let Some(owner) = parent_class {
            make_id(&[owner, name])
        } else {
            let written = make_id(&[&self.stem, name]);
            self.registry
                .resolve(&written, name, DeclKind::Fn, &self.seen)
        };
        let label = if parent_class.is_some() {
            format!(".{name}()")
        } else {
            format!("{name}()")
        };
        self.add_node(&id, &label, line);
        if let Some(slot) = self.node_mut(&id) {
            slot.callable = true;
        }
        if let Some(owner) = parent_class {
            self.add_edge(owner, &id, "method", line, None);
            self.methods
                .insert((owner.to_owned(), name.to_owned()), id.clone());
            self.method_owners.insert(id.clone(), owner.to_owned());
        } else {
            self.add_edge(&self.file_id.clone(), &id, "contains", line, None);
            self.free.insert(name.to_owned(), id.clone());
        }
        if let Some(body) = node.child_by_field_name("body") {
            self.bodies.push((id.clone(), body));
            self.scan_nested(body, &id);
        }
        self.record_param_fields(node, parent_class);
    }

    fn lexical(&mut self, node: Node<'t>, parent_class: Option<&str>) {
        if parent_class.is_some() || !module_level(node) {
            return;
        }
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
            if name_node.kind() != "identifier" {
                continue;
            }
            let name = text(name_node, self.source);
            if normalize_id(name).is_empty() {
                continue;
            }
            let value = child.child_by_field_name("value");
            let line = line(child);
            if value.is_some_and(|value| FUNCTION_VALUES.contains(&value.kind())) {
                let written = make_id(&[&self.stem, name]);
                let id = self
                    .registry
                    .resolve(&written, name, DeclKind::Fn, &self.seen);
                self.add_node(&id, &format!("{name}()"), line);
                if let Some(slot) = self.node_mut(&id) {
                    slot.callable = true;
                }
                self.add_edge(&self.file_id.clone(), &id, "contains", line, None);
                self.free.insert(name.to_owned(), id.clone());
                if let Some(value) = value
                    && let Some(body) = value.child_by_field_name("body")
                {
                    self.bodies.push((id.clone(), body));
                    self.scan_nested(body, &id);
                }
                continue;
            }
            let interesting = exported
                || value.is_some_and(|value| {
                    matches!(
                        value.kind(),
                        "object"
                            | "array"
                            | "as_expression"
                            | "satisfies_expression"
                            | "call_expression"
                            | "new_expression"
                            | "number"
                            | "string"
                            | "true"
                            | "false"
                    )
                });
            if !interesting {
                continue;
            }
            let written = make_id(&[&self.stem, name]);
            let id = self
                .registry
                .resolve(&written, name, DeclKind::Var, &self.seen);
            self.add_node(&id, name, line);
            self.add_edge(&self.file_id.clone(), &id, "contains", line, None);
        }
    }

    fn enum_member(&mut self, node: Node<'t>, parent_class: Option<&str>) {
        let Some(owner) = parent_class else {
            return;
        };
        let name_node = if node.kind() == "property_identifier" {
            Some(node)
        } else {
            node.child_by_field_name("name")
        };
        let Some(name_node) = name_node else {
            return;
        };
        let mut name = text(name_node, self.source).to_owned();
        if name_node.kind() == "string" {
            name = name.trim_matches(['\'', '"', '`']).to_owned();
        }
        if name.is_empty() {
            return;
        }
        let id = make_id(&[owner, &name]);
        if self.seen.contains(&id) {
            return;
        }
        let line = line(node);
        self.add_node(&id, &name, line);
        self.add_edge(owner, &id, "case_of", line, None);
        if node.kind() == "enum_assignment"
            && let Some(value) = node.child_by_field_name("value")
        {
            self.walk(value, parent_class);
        }
    }

    fn class_field(&mut self, node: Node<'t>, parent_class: Option<&str>) {
        let Some(owner) = parent_class else {
            return;
        };
        let name = field_text(node, "name", self.source)
            .or_else(|| field_text(node, "property", self.source));
        let Some(name) = name else {
            return;
        };
        if let Some(value) = node.child_by_field_name("value")
            && FUNCTION_VALUES.contains(&value.kind())
        {
            let id = make_id(&[owner, name]);
            let line = line(node);
            self.add_node(&id, &format!(".{name}()"), line);
            if let Some(slot) = self.node_mut(&id) {
                slot.callable = true;
            }
            self.add_edge(owner, &id, "method", line, None);
            self.methods
                .insert((owner.to_owned(), name.to_owned()), id.clone());
            self.method_owners.insert(id.clone(), owner.to_owned());
            if let Some(body) = value.child_by_field_name("body") {
                self.bodies.push((id, body));
            }
            return;
        }
        if let Some(ty) = field_type(node, self.source) {
            self.fields
                .entry(owner.to_owned())
                .or_default()
                .insert(name.to_owned(), ty);
        }
    }

    fn record_param_fields(&mut self, node: Node<'t>, parent_class: Option<&str>) {
        let Some(owner) = parent_class else {
            return;
        };
        if field_text(node, "name", self.source) != Some("constructor") {
            return;
        }
        let Some(params) = node.child_by_field_name("parameters") else {
            return;
        };
        for param in children(params) {
            if !matches!(param.kind(), "required_parameter" | "optional_parameter") {
                continue;
            }
            let accessibility = children(param).into_iter().any(|child| {
                matches!(
                    child.kind(),
                    "accessibility_modifier" | "readonly" | "override_modifier"
                )
            });
            if !accessibility {
                continue;
            }
            let Some(pattern) = param.child_by_field_name("pattern") else {
                continue;
            };
            if pattern.kind() != "identifier" {
                continue;
            }
            if let Some(ty) = param
                .child_by_field_name("type")
                .and_then(|annotation| bare_type(annotation, self.source))
            {
                self.fields
                    .entry(owner.to_owned())
                    .or_default()
                    .insert(text(pattern, self.source).to_owned(), ty);
            }
        }
    }

    fn named_type(&mut self, name: &str, line: usize) -> String {
        if let Some(id) = self.classes.get(name) {
            return id.clone();
        }
        let local = make_id(&[&self.stem, name]);
        if self.seen.contains(&local) {
            return local;
        }
        let id = make_id(&[name]);
        self.insert_node(crate::schema::Node {
            id: id.clone(),
            label: name.to_owned(),
            source_location: Some(format!("L{line}")),
            origin_file: Some(self.path.to_owned()),
            ..crate::schema::Node::default()
        });
        id
    }

    fn take_imports(&mut self, emit: crate::typescript::imports::ImportEmit) {
        for (local, imported) in emit.aliases {
            self.aliases.insert(local, imported);
        }
        self.default_imports.extend(emit.defaults);
        self.edges.extend(emit.edges);
    }
}

fn module_level(node: Node) -> bool {
    let Some(parent) = node.parent() else {
        return false;
    };
    parent.kind() == "program"
        || (parent.kind() == "export_statement"
            && parent
                .parent()
                .is_some_and(|grand| grand.kind() == "program"))
}

fn heritage_names(node: Node, source: &str) -> Vec<String> {
    let mut names = Vec::new();
    for child in children(node) {
        if !child.is_named() {
            continue;
        }
        match child.kind() {
            "identifier" | "type_identifier" | "nested_type_identifier" | "member_expression" => {
                names.push(text(child, source).to_owned());
            }
            "generic_type" => {
                if let Some(name) = child.child_by_field_name("name") {
                    names.push(text(name, source).to_owned());
                }
            }
            _ => {}
        }
    }
    names
}

fn default_decl_name(node: Node, source: &str) -> Option<String> {
    node.child_by_field_name("declaration")
        .and_then(|declaration| field_text(declaration, "name", source))
        .map(str::to_owned)
}

fn field_type(node: Node, source: &str) -> Option<String> {
    if let Some(annotation) = node.child_by_field_name("type")
        && let Some(name) = bare_type(annotation, source)
    {
        return Some(name);
    }
    let value = node.child_by_field_name("value")?;
    if value.kind() != "new_expression" {
        return None;
    }
    let ctor = value.child_by_field_name("constructor")?;
    matches!(ctor.kind(), "identifier" | "type_identifier").then(|| text(ctor, source).to_owned())
}

fn bare_type(annotation: Node, source: &str) -> Option<String> {
    let mut idents = Vec::new();
    for child in children(annotation) {
        if child.kind() == "type_identifier" {
            idents.push(text(child, source).to_owned());
        } else if child.is_named() {
            return None;
        }
    }
    (idents.len() == 1).then(|| idents.remove(0))
}
