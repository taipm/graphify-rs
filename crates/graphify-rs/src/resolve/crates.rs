// Ported from graphify/extract.py:5494-5528, graphify/symbol_resolution.py:338-354
// and graphify/cargo_introspect.py:30-50

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::{fs, path};

use toml::{Table, Value};

use crate::resolve::paths::parent;
use crate::schema::Node;

#[derive(Debug, Default)]
pub struct Crates {
    by_directory: HashMap<String, CrateOf>,
}

#[derive(Debug, Clone, Default)]
struct CrateOf {
    package: Option<String>,
    root: Option<PathBuf>,
}

impl Crates {
    pub fn new(root: &Path, nodes: &[Node]) -> Self {
        let root = path::absolute(root).unwrap_or_else(|_| root.to_owned());
        let directories: BTreeSet<&str> = nodes
            .iter()
            .filter(|node| node.source_file.ends_with(".rs"))
            .filter_map(|node| parent(&node.source_file))
            .collect();
        let mut manifests = Manifests::default();
        let by_directory = directories
            .into_iter()
            .map(|directory| {
                let crate_of = CrateOf {
                    package: manifests.package(&root, directory),
                    root: manifests.crate_root(&root.join(directory)),
                };
                (directory.to_owned(), crate_of)
            })
            .collect();
        Self { by_directory }
    }

    pub fn package(&self, file: &str) -> Option<&str> {
        self.crate_of(file)?.package.as_deref()
    }

    pub fn root(&self, file: &str) -> Option<&Path> {
        self.crate_of(file)?.root.as_deref()
    }

    pub fn packages(&self) -> BTreeSet<&str> {
        self.by_directory
            .values()
            .filter_map(|crate_of| crate_of.package.as_deref())
            .collect()
    }

    fn crate_of(&self, file: &str) -> Option<&CrateOf> {
        self.by_directory.get(parent(file)?)
    }
}

#[derive(Debug, Clone)]
enum Manifest {
    Missing,
    Unnamed,
    Package(String),
}

#[derive(Debug, Default)]
struct Manifests {
    read: HashMap<PathBuf, Manifest>,
}

impl Manifests {
    fn package(&mut self, root: &Path, directory: &str) -> Option<String> {
        let mut current = Some(directory);
        while let Some(directory) = current {
            if let Manifest::Package(name) = self.manifest(&root.join(directory)) {
                return Some(name);
            }
            current = parent(directory);
        }
        None
    }

    fn crate_root(&mut self, directory: &Path) -> Option<PathBuf> {
        directory
            .ancestors()
            .find(|ancestor| !matches!(self.manifest(ancestor), Manifest::Missing))
            .or_else(|| {
                directory
                    .ancestors()
                    .find(|ancestor| ancestor.ends_with("src"))?
                    .parent()
            })
            .map(Path::to_owned)
    }

    fn manifest(&mut self, directory: &Path) -> Manifest {
        self.read
            .entry(directory.to_owned())
            .or_insert_with(|| read_manifest(&directory.join("Cargo.toml")))
            .clone()
    }
}

fn read_manifest(path: &Path) -> Manifest {
    if !path.is_file() {
        return Manifest::Missing;
    }
    let name = fs::read_to_string(path)
        .ok()
        .and_then(|text| text.parse::<Table>().ok())
        .and_then(|manifest| {
            let name = manifest
                .get("package")?
                .get("name")
                .and_then(Value::as_str)?;
            (!name.is_empty()).then(|| name.replace('-', "_"))
        });
    name.map_or(Manifest::Unnamed, Manifest::Package)
}
