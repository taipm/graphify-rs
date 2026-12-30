// Ported from graphify/extractors/rust.py:1140-1206 and graphify/extractors/rust.py:1284-1368

use tree_sitter::Node;

use crate::builtins::LANGUAGE_GLOBALS;
use crate::rust::Extractor;
use crate::rust::syntax::{
    field_text, first_segment, last_segment, qualifier_type, text, unwrap_receiver,
};

const MAX_CHAIN_DEPTH: usize = 16;

#[derive(Debug)]
pub enum Receiver<'t> {
    SelfValue,
    Literal {
        owner: Option<String>,
        qualifier: &'t str,
    },
    Factory {
        owner: Option<String>,
        callee: &'t str,
        qualifier: Option<&'t str>,
    },
    Chain {
        owner: Option<String>,
    },
    Unknown,
}

struct Qualified<'t> {
    written: &'t str,
    type_name: Option<String>,
    importable: bool,
    in_file: bool,
}

impl<'t> Extractor<'t> {
    pub(super) fn receiver(&self, value: Node<'t>, self_type: Option<&'t str>) -> Receiver<'t> {
        if value.kind() == "self" {
            return Receiver::SelfValue;
        }
        let Some(value) = unwrap_receiver(value) else {
            return Receiver::Unknown;
        };
        match value.kind() {
            "struct_expression" => self.literal_receiver(value, self_type),
            "call_expression" => self.call_receiver(value, self_type),
            _ => Receiver::Unknown,
        }
    }

    fn literal_receiver(&self, value: Node<'t>, self_type: Option<&'t str>) -> Receiver<'t> {
        let name = field_text(value, "name", self.source).unwrap_or_default();
        let named = self.qualified(name, self_type);
        if named.type_name.is_none() || !named.importable {
            return Receiver::Unknown;
        }
        Receiver::Literal {
            owner: named.type_name.filter(|_| named.in_file),
            qualifier: named.written,
        }
    }

    fn call_receiver(&self, value: Node<'t>, self_type: Option<&'t str>) -> Receiver<'t> {
        let Some(function) = value.child_by_field_name("function") else {
            return Receiver::Unknown;
        };
        match function.kind() {
            "scoped_identifier" => {
                let callee = field_text(function, "name", self.source);
                let path = field_text(function, "path", self.source).unwrap_or_default();
                let named = self.qualified(path, self_type);
                match callee {
                    Some(callee) if named.importable && !named.written.is_empty() => {
                        Receiver::Factory {
                            owner: self.associated_return(&named, callee),
                            callee,
                            qualifier: Some(named.written),
                        }
                    }
                    _ => Receiver::Unknown,
                }
            }
            "identifier" => match text(function, self.source) {
                callee if LANGUAGE_GLOBALS.contains(&callee) => Receiver::Unknown,
                callee => Receiver::Factory {
                    owner: self.function_return(callee),
                    callee,
                    qualifier: None,
                },
            },
            "field_expression" => Receiver::Chain {
                owner: self.expression_type(value, self_type, 0),
            },
            _ => Receiver::Unknown,
        }
    }

    fn expression_type(
        &self,
        expression: Node<'t>,
        self_type: Option<&'t str>,
        depth: usize,
    ) -> Option<String> {
        if depth > MAX_CHAIN_DEPTH {
            return None;
        }
        let expression = unwrap_receiver(expression)?;
        match expression.kind() {
            "self" => self_type.map(str::to_owned),
            "struct_expression" => {
                let named = self.qualified(field_text(expression, "name", self.source)?, self_type);
                named
                    .type_name
                    .filter(|name| named.in_file && !name.is_empty())
            }
            "call_expression" => {
                let function = expression.child_by_field_name("function")?;
                match function.kind() {
                    "scoped_identifier" => {
                        let path = field_text(function, "path", self.source)?;
                        let callee = field_text(function, "name", self.source)?;
                        self.associated_return(&self.qualified(path, self_type), callee)
                    }
                    "identifier" => {
                        let callee = text(function, self.source);
                        let global = LANGUAGE_GLOBALS.contains(&callee);
                        self.function_return(callee).filter(|_| !global)
                    }
                    "field_expression" => {
                        let method = field_text(function, "field", self.source)?;
                        let value = function.child_by_field_name("value")?;
                        let owner = self.expression_type(value, self_type, depth + 1)?;
                        self.method_return(&owner, method)
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn qualified(&self, path: &'t str, self_type: Option<&'t str>) -> Qualified<'t> {
        let path = path.trim();
        let type_name = qualifier_type(path);
        if type_name.as_deref() == Some("Self") {
            let written = self_type.unwrap_or_default();
            return Qualified {
                written,
                type_name: Some(written.to_owned()),
                importable: true,
                in_file: true,
            };
        }
        let first = first_segment(path);
        let importable = self.comes_from_this_crate(first);
        Qualified {
            written: path,
            type_name,
            importable,
            in_file: importable && (!path.contains("::") || first == "self"),
        }
    }

    fn associated_return(&self, named: &Qualified, callee: &'t str) -> Option<String> {
        let owner = named.type_name.as_deref().filter(|_| named.in_file)?;
        self.method_return(owner, callee)
    }

    fn method_return(&self, owner: &str, method: &'t str) -> Option<String> {
        let returns = self.method_returns.get(&(last_segment(owner), method))?;
        returns.first().filter(|_| returns.len() == 1).cloned()
    }

    fn function_return(&self, function: &str) -> Option<String> {
        let returns = self.function_returns.get(function)?;
        returns.first().filter(|_| returns.len() == 1).cloned()
    }
}
