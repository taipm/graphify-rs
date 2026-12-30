// Ported from graphify/extractors/rust.py:1110-1138 and graphify/extractors/rust.py:1208-1464

use std::collections::{HashMap, HashSet};

use tree_sitter::Node;

use crate::builtins::LANGUAGE_GLOBALS;
use crate::rust::macros::argument_calls;
use crate::rust::names::{BUILTIN_TYPES, COMMON_METHODS, EXPRESSION_MACROS};
use crate::rust::receiver::Receiver;
use crate::rust::syntax::{
    child_of_kind, children, field_text, first_segment, last_segment, line, qualifier_type,
    starts_uppercase, text,
};
use crate::rust::{Body, Extractor, Owner};
use crate::schema::{Confidence, Edge, RawCall, RustReceiver};
use std::sync::Arc;

#[derive(Debug, Default)]
pub struct Calls {
    pub edges: Vec<Edge>,
    pub raw_calls: Vec<RawCall>,
}

enum Shape<'t> {
    Bare,
    Scoped {
        path: &'t str,
        owner: Option<String>,
    },
    Method(Receiver<'t>),
}

struct Caller<'e, 't> {
    id: &'e str,
    self_type: Option<&'t str>,
    impl_key: Option<&'e str>,
}

struct CallWalker<'e, 't> {
    file: &'e Extractor<'t>,
    items: HashMap<&'e str, &'e str>,
    methods: HashMap<&'e str, &'e str>,
    data: HashSet<&'e str>,
    seen: HashSet<(String, String)>,
    argument_edges: Vec<Edge>,
    calls: Calls,
}

pub fn extract(file: &Extractor) -> Calls {
    let mut walker = CallWalker::new(file);
    for body in &file.bodies {
        walker.walk(body);
    }
    for edge in walker.argument_edges {
        if walker
            .seen
            .insert((edge.source.to_string(), edge.target.to_string()))
        {
            walker.calls.edges.push(edge);
        }
    }
    walker.calls
}

impl<'e, 't> CallWalker<'e, 't> {
    fn new(file: &'e Extractor<'t>) -> Self {
        let mut items = HashMap::new();
        let mut methods = HashMap::new();
        let mut data = HashSet::new();
        for node in &file.nodes {
            let label = node.label.as_ref();
            let name = label.trim_matches(['(', ')']).trim_start_matches('.');
            if !label.starts_with('.') {
                items.insert(name, node.id.as_ref());
            } else if label.ends_with(')') {
                methods.insert(name, node.id.as_ref());
            }
            if !label.ends_with([')', '!']) {
                data.insert(node.id.as_ref());
            }
        }
        Self {
            file,
            items,
            methods,
            data,
            seen: HashSet::new(),
            argument_edges: Vec::new(),
            calls: Calls::default(),
        }
    }

    fn walk(&mut self, body: &'e Body<'t>) {
        let implementor = body
            .owner
            .as_deref()
            .and_then(|owner| owner.implementor.as_ref());
        let caller = Caller {
            id: &body.caller,
            self_type: body.owner.as_deref().and_then(Owner::self_type),
            impl_key: implementor.and_then(|implementor| implementor.impl_key.as_deref()),
        };
        let mut stack = vec![body.block];
        while let Some(node) = stack.pop() {
            match node.kind() {
                "function_item" => continue,
                "macro_invocation" => self.macro_invocation(node, &caller),
                "call_expression" => self.call(node, &caller),
                _ => {}
            }
            stack.extend(children(node).into_iter().rev());
        }
    }

    fn macro_invocation(&mut self, node: Node<'t>, caller: &Caller<'e, 't>) {
        let source = self.file.source;
        let Some(invoked) = node.child_by_field_name("macro") else {
            return;
        };
        if invoked.kind() == "identifier"
            && let Some(target) = self.file.macros.get(text(invoked, source))
        {
            self.link(caller.id, target, line(node));
        }
        let name = match invoked.kind() {
            "scoped_identifier" => field_text(invoked, "name", source).unwrap_or_default(),
            _ => text(invoked, source),
        };
        let Some(arguments) = child_of_kind(node, "token_tree") else {
            return;
        };
        if !EXPRESSION_MACROS.contains(&name) {
            return;
        }
        for call in argument_calls(arguments, source) {
            if starts_uppercase(call.callee)
                || LANGUAGE_GLOBALS.contains(&call.callee)
                || BUILTIN_TYPES.contains(&call.callee)
                || is_common_method(call.callee)
            {
                continue;
            }
            match self.items.get(call.callee) {
                Some(target) if self.data.contains(target) || *target == caller.id => {}
                Some(target) => {
                    let mut edge = self.file.edge(caller.id, target, "calls", call.line);
                    edge.context = Some("macro_argument_call".to_owned());
                    edge.confidence = Confidence::Inferred;
                    edge.confidence_score = Some(0.85);
                    self.argument_edges.push(edge);
                }
                None => {
                    let raw_call = self.raw_call(caller, call.callee, call.line);
                    self.calls.raw_calls.push(raw_call);
                }
            }
        }
    }

    fn call(&mut self, node: Node<'t>, caller: &Caller<'e, 't>) {
        let Some((callee, shape)) = self.shape(node, caller) else {
            return;
        };
        let builtin =
            BUILTIN_TYPES.contains(&callee) && !self.file.census.defined_types.contains(callee);
        if LANGUAGE_GLOBALS.contains(&callee) || builtin {
            return;
        }
        match self.target(callee, &shape, caller) {
            Some(target) if target != caller.id => self.link(caller.id, target, line(node)),
            _ => self.defer(callee, shape, caller, line(node)),
        }
    }

    fn shape(&self, node: Node<'t>, caller: &Caller<'e, 't>) -> Option<(&'t str, Shape<'t>)> {
        let source = self.file.source;
        let function = node.child_by_field_name("function")?;
        match function.kind() {
            "identifier" => Some((text(function, source), Shape::Bare)),
            "field_expression" => {
                let receiver = function
                    .child_by_field_name("value")
                    .map_or(Receiver::Unknown, |value| {
                        self.file.receiver(value, caller.self_type)
                    });
                let callee = field_text(function, "field", source)?;
                Some((callee, Shape::Method(receiver)))
            }
            "scoped_identifier" => {
                let path = field_text(function, "path", source).unwrap_or_default();
                let owner = qualifier_type(path).map(|name| match name.as_str() {
                    "Self" => caller.self_type.unwrap_or_default().to_owned(),
                    _ => name,
                });
                let callee = field_text(function, "name", source)?;
                Some((callee, Shape::Scoped { path, owner }))
            }
            _ => None,
        }
    }

    fn target(
        &self,
        callee: &'t str,
        shape: &Shape<'t>,
        caller: &Caller<'e, 't>,
    ) -> Option<&'e str> {
        let item = || self.items.get(callee).copied();
        let method = || self.methods.get(callee).copied();
        match shape {
            Shape::Bare => item(),
            Shape::Scoped {
                owner: Some(owner), ..
            } => self
                .method_of(owner, callee)
                .or_else(|| item().filter(|id| self.data.contains(id))),
            Shape::Scoped { path, owner: None } => {
                let module = path.rsplit("::").next().unwrap_or(path).trim();
                let in_file = *path == "self" || self.file.census.inline_modules.contains(module);
                item().filter(|_| in_file)
            }
            Shape::Method(Receiver::SelfValue) => match caller.self_type {
                Some(self_type) => self.method_of(self_type, callee),
                None => method(),
            },
            Shape::Method(Receiver::Chain { owner }) => self.method_of(owner.as_deref()?, callee),
            Shape::Method(Receiver::Literal { owner, .. } | Receiver::Factory { owner, .. }) => {
                match owner {
                    Some(owner) => self.method_of(owner, callee),
                    None => method(),
                }
            }
            Shape::Method(Receiver::Unknown) => method(),
        }
    }

    fn method_of(&self, owner: &str, callee: &'t str) -> Option<&'e str> {
        let owned = self.file.methods.get(&(last_segment(owner), callee))?;
        owned
            .first()
            .filter(|_| owned.len() == 1)
            .map(String::as_str)
    }

    fn link(&mut self, caller: &str, target: &str, line: usize) {
        if caller == target || !self.seen.insert((caller.to_owned(), target.to_owned())) {
            return;
        }
        let (relation, context) = if self.data.contains(target) {
            ("references", "constructor")
        } else {
            ("calls", "call")
        };
        let mut edge = self.file.edge(caller, target, relation, line);
        edge.context = Some(context.to_owned());
        self.calls.edges.push(edge);
    }

    fn defer(&mut self, callee: &str, shape: Shape<'t>, caller: &Caller<'e, 't>, line: usize) {
        let mut raw_call = self.raw_call(caller, callee, line);
        let mut pinned = false;
        match shape {
            Shape::Scoped { path, .. } => {
                if path.is_empty() || !self.file.comes_from_this_crate(first_segment(path)) {
                    return;
                }
                raw_call.is_scoped_call = true;
                raw_call.scope_qualifier = Some(path.to_owned());
                pinned = true;
            }
            Shape::Bare => {}
            Shape::Method(receiver) => {
                raw_call.is_member_call = true;
                raw_call.rust_receiver = match receiver {
                    Receiver::Chain { .. } => return,
                    Receiver::Unknown => None,
                    Receiver::SelfValue => caller.self_type.map(|name| RustReceiver::SelfType {
                        name: name.to_owned(),
                        impl_key: caller.impl_key.map(str::to_owned),
                    }),
                    Receiver::Literal { qualifier, .. } => {
                        (!qualifier.is_empty()).then(|| RustReceiver::Literal {
                            qualifier: qualifier.to_owned(),
                        })
                    }
                    Receiver::Factory {
                        callee, qualifier, ..
                    } => {
                        pinned = true;
                        Some(RustReceiver::Factory {
                            callee: callee.to_owned(),
                            qualifier: qualifier.map(str::to_owned),
                        })
                    }
                };
            }
        }
        if pinned || !is_common_method(callee) {
            self.calls.raw_calls.push(raw_call);
        }
    }

    fn raw_call(&self, caller: &Caller<'e, 't>, callee: &str, line: usize) -> RawCall {
        RawCall {
            caller_nid: Arc::from(caller.id.to_owned()),
            callee: Arc::from(callee.to_owned()),
            source_file: Arc::from(self.file.path.to_owned()),
            source_location: Some(format!("L{line}")),
            ..RawCall::default()
        }
    }
}

fn is_common_method(name: &str) -> bool {
    COMMON_METHODS.contains(&name.to_lowercase().as_str())
}
