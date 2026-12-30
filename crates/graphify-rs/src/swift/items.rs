// Ported from graphify/extractors/engine.py:12264-12542, graphify/extractors/engine.py:13757-13831
// and graphify/extractors/engine.py:14028-14772 and graphify/extractors/engine.py:9403-9437
// and graphify/extractors/engine.py:14567-14608

use tree_sitter::Node;

use crate::ids::{DeclKind, make_id, normalize_id};
use crate::swift::Extractor;
use crate::swift::names::{
    attribute_type_name, classify_base, collect_type_refs, constructor_type, declaration_keyword,
    factory_call, find_body, function_name, member_nid, property_name, property_type_node,
    receiver_type_name, type_decl_name, user_type_name,
};
use crate::syntax::{children, line, text};

impl<'t> Extractor<'t> {
    pub(super) fn class(&mut self, node: Node<'t>, parent_class: Option<&str>) {
        let class_name = type_decl_name(node, self.source);
        if class_name.is_empty() || normalize_id(class_name).is_empty() {
            return;
        }
        let written = match parent_class {
            Some(parent) => make_id(&[parent, class_name]),
            None => make_id(&[&self.stem, class_name]),
        };
        let line = line(node);
        let class_nid = self.declare(&written, class_name, DeclKind::Type, class_name, line);
        let type_path = parent_class
            .and_then(|parent| self.type_paths.get(parent).cloned())
            .map(|parent| format!("{parent}.{class_name}"))
            .unwrap_or_else(|| class_name.to_owned());
        self.type_paths.insert(class_nid.clone(), type_path.clone());
        if let Some(slot) = self.node_mut(&class_nid) {
            slot.callable = true;
            slot.callable_class = true;
            let mut metadata = slot.metadata.take().unwrap_or_default();
            metadata.insert("type_path".to_owned(), serde_json::Value::String(type_path));
            if node.kind() == "class_declaration" && declaration_keyword(node) == Some("extension")
            {
                metadata.insert("swift_extension".to_owned(), serde_json::Value::Bool(true));
            }
            slot.metadata = Some(metadata);
        }
        if let Some(parent) = parent_class.filter(|parent| *parent != class_nid) {
            self.add_edge(parent, &class_nid, "contains", line, None, None);
        } else {
            self.add_edge(
                &self.file_id.clone(),
                &class_nid,
                "contains",
                line,
                None,
                None,
            );
        }
        self.inherit(node, &class_nid, line);
        if let Some(body) = find_body(node) {
            for child in children(body) {
                self.walk_member(child, &class_nid);
            }
        }
    }

    fn walk_member(&mut self, node: Node<'t>, parent_class: &str) {
        match node.kind() {
            "class_declaration" | "protocol_declaration" => self.class(node, Some(parent_class)),
            "function_declaration"
            | "protocol_function_declaration"
            | "init_declaration"
            | "deinit_declaration"
            | "subscript_declaration"
            | "macro_declaration" => self.function(node, Some(parent_class)),
            "property_declaration" => self.property(node, parent_class),
            "enum_entry" => self.enum_entry(node, parent_class),
            "ERROR" => {
                for child in children(node) {
                    self.walk_member(child, parent_class);
                }
            }
            _ => {
                for child in children(node) {
                    self.walk_member(child, parent_class);
                }
            }
        }
    }

    fn inherit(&mut self, node: Node<'t>, class_nid: &str, line: usize) {
        let swift_kind = if node.kind() == "class_declaration" {
            declaration_keyword(node)
        } else {
            Some("protocol")
        };
        let mut seen_first = false;
        for child in children(node) {
            if child.kind() != "inheritance_specifier" {
                continue;
            }
            let mut base_name = None;
            let mut user_type = None;
            for sub in children(child) {
                if sub.kind() == "user_type" {
                    user_type = Some(sub);
                    base_name = user_type_name(sub, self.source);
                    break;
                }
                if sub.kind() == "type_identifier" {
                    base_name = Some(text(sub, self.source)).filter(|name| !name.is_empty());
                    break;
                }
            }
            let Some(base_name) = base_name else {
                continue;
            };
            let base_nid = self.stub_or_local(base_name);
            let relation = if node.kind() == "protocol_declaration" {
                "inherits"
            } else {
                classify_base(
                    base_name,
                    swift_kind,
                    !seen_first,
                    &self.protocols,
                    &self.classes,
                )
            };
            seen_first = true;
            self.add_edge(class_nid, &base_nid, relation, line, None, None);
            self.bases
                .entry(class_nid.to_owned())
                .or_default()
                .push(base_nid);
            if let Some(user_type) = user_type {
                for arg_child in children(user_type) {
                    if arg_child.kind() != "type_arguments" {
                        continue;
                    }
                    for arg in children(arg_child).into_iter().filter(Node::is_named) {
                        let mut refs = Vec::new();
                        collect_type_refs(Some(arg), self.source, true, &mut refs);
                        for (ref_name, _) in refs {
                            let target = self.named(&ref_name);
                            self.add_edge(
                                class_nid,
                                &target,
                                "references",
                                line,
                                Some("generic_arg"),
                                None,
                            );
                        }
                    }
                }
            }
        }
    }

    pub(super) fn function(&mut self, node: Node<'t>, parent_class: Option<&str>) {
        let Some(func_name) = function_name(node, self.source) else {
            return;
        };
        if normalize_id(func_name).is_empty() {
            return;
        }
        let line = line(node);
        let func_nid = if let Some(parent) = parent_class {
            let nid = if matches!(
                node.kind(),
                "function_declaration" | "protocol_function_declaration"
            ) {
                member_nid(
                    parent,
                    node,
                    func_name,
                    self.source,
                    &mut self.member_groups,
                    &mut self.file_member_names,
                )
            } else {
                make_id(&[parent, func_name])
            };
            let label = format!(".{func_name}()");
            self.add_node(&nid, &label, line);
            self.add_edge(parent, &nid, "method", line, None, None);
            self.methods
                .insert((parent.to_owned(), func_name.to_owned()), nid.clone());
            self.method_owner.insert(nid.clone(), parent.to_owned());
            nid
        } else {
            let written = make_id(&[&self.stem, func_name]);
            let label = format!("{func_name}()");
            let nid = self.declare(&written, func_name, DeclKind::Fn, &label, line);
            self.add_edge(&self.file_id.clone(), &nid, "contains", line, None, None);
            nid
        };
        if let Some(slot) = self.node_mut(&func_nid) {
            slot.callable = true;
        }
        self.function_types(node, &func_nid, line);
        if let Some(body) = find_body(node) {
            self.bodies.push((func_nid, body));
        }
    }

    fn function_types(&mut self, node: Node<'t>, func_nid: &str, line: usize) {
        for param in children(node) {
            if param.kind() != "parameter" {
                continue;
            }
            let type_node = param.child_by_field_name("type");
            let mut refs = Vec::new();
            collect_type_refs(type_node, self.source, false, &mut refs);
            let mut param_type = type_node.and_then(|ty| receiver_type_name(ty, self.source));
            for (ref_name, generic) in refs {
                let context = if generic {
                    "generic_arg"
                } else {
                    "parameter_type"
                };
                let target = self.named(&ref_name);
                if target != func_nid {
                    self.add_edge(func_nid, &target, "references", line, Some(context), None);
                }
                if param_type.is_none() && !generic {
                    param_type = Some(ref_name);
                }
            }
            if let Some(param_type) = param_type
                && let Some(name_node) = param.child_by_field_name("name")
            {
                let pname = text(name_node, self.source);
                if !pname.is_empty() {
                    self.type_table.insert(pname.to_owned(), param_type);
                }
            }
        }
        let Some(return_node) = node.child_by_field_name("return_type") else {
            return;
        };
        let mut refs = Vec::new();
        collect_type_refs(Some(return_node), self.source, false, &mut refs);
        let plain_return = return_node.kind() == "user_type"
            && refs.iter().filter(|(_, generic)| !*generic).count() == 1;
        for (ref_name, generic) in refs {
            let context = if generic {
                "generic_arg"
            } else {
                "return_type"
            };
            let target = self.named(&ref_name);
            if target == func_nid {
                continue;
            }
            let metadata = (plain_return && !generic).then(|| {
                let mut map = serde_json::Map::new();
                map.insert(
                    "swift_plain_return".to_owned(),
                    serde_json::Value::Bool(true),
                );
                map
            });
            self.add_edge(
                func_nid,
                &target,
                "references",
                line,
                Some(context),
                metadata,
            );
        }
    }

    pub(super) fn property(&mut self, node: Node<'t>, parent_class: &str) {
        let line = line(node);
        let mut prop_type = None;
        if let Some(type_anno) = property_type_node(node) {
            prop_type = receiver_type_name(type_anno, self.source);
            let mut refs = Vec::new();
            collect_type_refs(Some(type_anno), self.source, false, &mut refs);
            for (ref_name, generic) in refs {
                let context = if generic { "generic_arg" } else { "field" };
                let target = self.named(&ref_name);
                if target != parent_class {
                    self.add_edge(
                        parent_class,
                        &target,
                        "references",
                        line,
                        Some(context),
                        None,
                    );
                }
                if prop_type.is_none() && !generic {
                    prop_type = Some(ref_name);
                }
            }
        }
        let mut pending_factory = None;
        for child in children(node) {
            if matches!(child.kind(), "call_expression" | "macro_invocation") {
                self.initializers.push((parent_class.to_owned(), child));
                if prop_type.is_none() {
                    if let Some(ctor) = constructor_type(child, self.source) {
                        prop_type = Some(ctor);
                    } else {
                        pending_factory = factory_call(child, self.source);
                    }
                }
            } else if child.kind() == "navigation_expression"
                && prop_type.is_none()
                && let Some(head) = children(child).into_iter().next()
                && head.kind() == "simple_identifier"
            {
                let name = text(head, self.source);
                if name.chars().next().is_some_and(char::is_uppercase) {
                    prop_type = Some(name.to_owned());
                }
            }
        }
        if prop_type.is_none() {
            prop_type = attribute_type_name(node, self.source);
        }
        let prop_name = property_name(node, self.source);
        if let (Some(name), Some(prop_type)) = (prop_name, prop_type.as_ref()) {
            self.type_table.insert(name.to_owned(), prop_type.clone());
        } else if let (Some(name), Some(factory)) = (prop_name, pending_factory)
            && !self.factory.contains_key(name)
        {
            self.factory.insert(name.to_owned(), factory);
        }
        let bodies: Vec<Node> = children(node)
            .into_iter()
            .filter(|child| matches!(child.kind(), "computed_property" | "willset_didset_block"))
            .collect();
        if let (false, Some(name)) = (bodies.is_empty(), prop_name) {
            let prop_nid = make_id(&[parent_class, name]);
            self.add_node(&prop_nid, &format!(".{name}"), line);
            self.add_edge(parent_class, &prop_nid, "method", line, None, None);
            self.methods
                .insert((parent_class.to_owned(), name.to_owned()), prop_nid.clone());
            self.method_owner
                .insert(prop_nid.clone(), parent_class.to_owned());
            for body in bodies {
                self.bodies.push((prop_nid.clone(), body));
            }
        }
    }

    pub(super) fn enum_entry(&mut self, node: Node<'t>, parent_class: &str) {
        let line = line(node);
        for child in children(node) {
            if child.kind() == "simple_identifier" {
                let case_name = text(child, self.source);
                let case_nid = make_id(&[parent_class, case_name]);
                self.add_node(&case_nid, case_name, line);
                self.add_edge(parent_class, &case_nid, "case_of", line, None, None);
            }
        }
        for child in children(node) {
            if child.kind() != "enum_type_parameters" {
                continue;
            }
            for grand in children(child).into_iter().filter(Node::is_named) {
                let mut refs = Vec::new();
                collect_type_refs(Some(grand), self.source, false, &mut refs);
                for (ref_name, generic) in refs {
                    let context = if generic { "generic_arg" } else { "type" };
                    let target = self.named(&ref_name);
                    if target != parent_class {
                        self.add_edge(
                            parent_class,
                            &target,
                            "references",
                            line,
                            Some(context),
                            None,
                        );
                    }
                }
            }
        }
    }
}
