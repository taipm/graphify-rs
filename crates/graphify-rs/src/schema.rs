// Ported from graphify/validate.py:4-7 and graphify/export.py:386-640

use std::collections::{BTreeSet, HashMap};
use std::ops::Not;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub const SCHEMA_VERSION: u32 = 1;
pub const GRAPHIFY_VERSION: &str = "0.9.137";
/// Increment when the facts stored in an extraction cache record change.
pub const CACHE_FACTS_VERSION: u32 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum FileType {
    #[default]
    Code,
    Document,
    Paper,
    Image,
    Rationale,
    Concept,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Default)]
#[serde(rename_all = "UPPERCASE")]
pub enum Confidence {
    Ambiguous,
    Inferred,
    #[default]
    Extracted,
}

impl Confidence {
    pub const fn default_score(self) -> f64 {
        match self {
            Self::Extracted => 1.0,
            Self::Inferred => 0.55,
            Self::Ambiguous => 0.2,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    Ast,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Node {
    pub id: Arc<str>,
    pub label: Arc<str>,
    #[serde(rename = "_callable", default, skip_serializing_if = "Not::not")]
    pub callable: bool,
    #[serde(rename = "_callable_class", default, skip_serializing_if = "Not::not")]
    pub callable_class: bool,
    #[serde(
        rename = "_ts_required_direct_methods",
        skip_serializing_if = "Vec::is_empty",
        default
    )]
    pub ts_required_direct_methods: Vec<String>,
    #[serde(rename = "_origin", skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
    #[serde(
        rename = "_rust_declaration_count",
        skip_serializing_if = "Option::is_none"
    )]
    pub rust_declaration_count: Option<u32>,
    #[serde(rename = "_rust_impl_key", skip_serializing_if = "Option::is_none")]
    pub rust_impl_key: Option<String>,
    #[serde(rename = "_rust_ret", skip_serializing_if = "Option::is_none")]
    pub rust_ret: Option<String>,
    #[serde(default, skip_serializing_if = "Not::not")]
    pub external: bool,
    pub file_type: FileType,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata: Option<Map<String, Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub norm_label: Option<String>,
    pub source_file: Arc<str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_location: Option<String>,
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub node_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ecosystem: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(skip)]
    pub origin_file: Option<String>,
    #[serde(skip)]
    pub rust_use_roots: BTreeSet<String>,
}

impl Node {
    pub fn is_package(&self) -> bool {
        self.node_type.as_deref() == Some("package")
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Evidence {
    pub confidence: Confidence,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confidence_score: Option<f64>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source_file: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_location: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReverseCall {
    pub source_file: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_location: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub also_seen: Vec<ReverseSite>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReverseSite {
    pub source_file: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_location: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RustUsePath {
    pub root: String,
    pub segments: Vec<String>,
    pub absolute: bool,
    pub written: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RustUseKind {
    Plain,
    Group,
    Binding,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RustReexport {
    pub label: String,
    pub root: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RustUse {
    pub kind: RustUseKind,
    pub local_name: Option<String>,
    pub reexport: Option<RustReexport>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Edge {
    pub source: Arc<str>,
    pub target: Arc<str>,
    pub relation: Arc<str>,
    #[serde(rename = "_origin", skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
    #[serde(
        rename = "_rust_use_module_path",
        skip_serializing_if = "Option::is_none"
    )]
    pub rust_use_path: Option<RustUsePath>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also_seen: Vec<Evidence>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reverse_call: Option<ReverseCall>,
    pub confidence: Confidence,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confidence_score: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    pub source_file: Arc<str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_location: Option<String>,
    #[serde(default, skip_serializing_if = "Not::not")]
    pub type_only: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weight: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata: Option<Map<String, Value>>,
    #[serde(skip)]
    pub rust_use: Option<RustUse>,
    #[serde(
        rename = "_python_reexport_names",
        skip_serializing_if = "Vec::is_empty",
        default
    )]
    pub python_reexport_names: Vec<String>,
    #[serde(skip)]
    pub python_import: Option<PythonImport>,
    #[serde(skip)]
    pub local_alias: Option<String>,
    #[serde(skip)]
    pub python_body_import: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RustReceiver {
    SelfType {
        name: String,
        impl_key: Option<String>,
    },
    Literal {
        qualifier: String,
    },
    Factory {
        callee: String,
        qualifier: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct RawCall {
    pub caller_nid: Arc<str>,
    pub callee: Arc<str>,
    pub is_member_call: bool,
    pub is_scoped_call: bool,
    pub indirect: bool,
    pub scope_qualifier: Option<String>,
    pub receiver: Option<String>,
    pub receiver_type: Option<String>,
    pub context: Option<String>,
    pub rust_receiver: Option<RustReceiver>,
    pub python_receiver_local: bool,
    pub python_receiver_shadowed: Option<bool>,
    pub python_dotted_receiver: Option<String>,
    pub python_ctor_receiver: Option<String>,
    pub python_attr_read: bool,
    pub python_local: Option<String>,
    pub python_import_file: Option<String>,
    #[serde(default, skip_serializing_if = "Not::not")]
    pub via_stub: bool,
    pub source_file: Arc<str>,
    pub source_location: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RustModule {
    pub file: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PythonImport {
    pub module: String,
    pub bindings: Vec<(String, String)>,
    pub module_binding: bool,
    pub target_file: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct FileExtraction {
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    pub raw_calls: Vec<RawCall>,
    pub rust_modules: Vec<RustModule>,
    pub python_unresolved:
        std::collections::HashMap<String, std::collections::HashMap<String, String>>,
    #[serde(default, skip_serializing_if = "std::collections::HashMap::is_empty")]
    pub swift_types: std::collections::HashMap<String, String>,
    #[serde(default, skip_serializing_if = "std::collections::HashMap::is_empty")]
    pub swift_factories: std::collections::HashMap<String, (String, String)>,
    #[serde(default, skip_serializing_if = "std::collections::HashMap::is_empty")]
    pub python_uses: std::collections::HashMap<String, PythonUseFacts>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PythonUseFacts {
    pub imports: Vec<UseImport>,
    pub defs: Vec<UseDef>,
    pub names: Vec<UseName>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UseImport {
    pub module: String,
    pub imported: String,
    pub local: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UseDef {
    pub name: String,
    pub line: String,
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UseName {
    pub name: String,
    pub start: usize,
    pub line: usize,
}

impl FileExtraction {
    pub fn intern_strings(&mut self) {
        let mut table: HashMap<Arc<str>, Arc<str>> = HashMap::new();
        let mut share = |value: &mut Arc<str>| {
            if let Some(existing) = table.get(value.as_ref()) {
                *value = Arc::clone(existing);
            } else {
                table.insert(Arc::clone(value), Arc::clone(value));
            }
        };
        for node in &mut self.nodes {
            share(&mut node.id);
            share(&mut node.label);
            share(&mut node.source_file);
        }
        for edge in &mut self.edges {
            share(&mut edge.source);
            share(&mut edge.target);
            share(&mut edge.relation);
            share(&mut edge.source_file);
        }
        for raw in &mut self.raw_calls {
            share(&mut raw.caller_nid);
            share(&mut raw.callee);
            share(&mut raw.source_file);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GraphMetadata {
    pub schema_version: u32,
    pub graphify_version: &'static str,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GraphJson {
    pub directed: bool,
    pub multigraph: bool,
    pub graph: GraphMetadata,
    pub nodes: Vec<Node>,
    pub links: Vec<Edge>,
    pub hyperedges: Vec<Value>,
}

impl GraphJson {
    pub fn new(nodes: Vec<Node>, links: Vec<Edge>) -> Self {
        Self {
            directed: false,
            multigraph: false,
            graph: GraphMetadata {
                schema_version: SCHEMA_VERSION,
                graphify_version: GRAPHIFY_VERSION,
            },
            nodes,
            links,
            hyperedges: Vec::new(),
        }
    }
}
