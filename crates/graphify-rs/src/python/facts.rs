use serde::{Serialize, Serializer};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fixture {
    Typed(String),
    Untyped,
}

impl Serialize for Fixture {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(match self {
            Self::Typed(class) => class,
            Self::Untyped => "?",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct PythonNode {
    #[serde(rename = "_py_fixture", skip_serializing_if = "Option::is_none")]
    pub fixture: Option<Fixture>,
    #[serde(rename = "_py_property", skip_serializing_if = "std::ops::Not::not")]
    pub is_property: bool,
    #[serde(rename = "_py_return_type", skip_serializing_if = "Option::is_none")]
    pub return_type: Option<String>,
    #[serde(
        rename = "_python_annotation_module",
        skip_serializing_if = "Option::is_none"
    )]
    pub annotation_module: Option<String>,
}

/// What an import edge binds in the importing file.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ImportBinding {
    pub target_file: Option<String>,
    pub alias: Option<String>,
    pub plain: Option<PlainBinding>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlainBinding {
    Undotted,
    Dotted(String),
    Renamed,
}

pub type Span = (usize, usize);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PythonReceiver {
    Instance,
    Super,
    TypedAttribute {
        class: String,
    },
    Constructed {
        class: String,
        module: Option<String>,
    },
    ModulePath(String),
    Name {
        name: String,
        binding: NameBinding,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NameBinding {
    Free,
    PlainImport,
    CallResult(Span),
    FixtureParameter,
    Typed { class: String, exact: bool },
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PythonCall {
    pub receiver: Option<PythonReceiver>,
    pub site: Option<Span>,
    pub is_property_read: bool,
    pub names_a_stub: bool,
    pub names_a_local_import: bool,
    pub imported_from: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedName {
    pub name: String,
    pub alias: Option<String>,
    pub stays_bound: bool,
}

impl ImportedName {
    pub fn local(&self) -> &str {
        self.alias.as_deref().unwrap_or(&self.name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FromImport {
    pub level: usize,
    pub module: String,
    pub written: String,
    pub names: Vec<ImportedName>,
    pub is_wildcard: bool,
    pub is_top_level: bool,
    pub scope: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportKind {
    Plain(Vec<ImportedName>),
    From(FromImport),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportStatement {
    pub kind: ImportKind,
    pub line: usize,
    pub is_type_only: bool,
    pub is_in_function: bool,
}

/// A name used at a line, with the node id of the definition that uses it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameUse {
    pub user: String,
    pub name: String,
    pub line: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PythonFile {
    pub path: String,
    pub imports: Vec<ImportStatement>,
    pub calls: Vec<NameUse>,
    pub references: Vec<NameUse>,
    pub sys_path: Vec<String>,
}
