// Ported from graphify/extract.py:5530-5777

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use crate::resolve::crates::Crates;
use crate::resolve::paths::{file_name, join, parent, rust_stem};
use crate::schema::{FileExtraction, Node, RustModule, RustUsePath};

pub fn bind_imports(corpus: &mut FileExtraction, crates: &Crates) {
    let tree = ModuleTree::new(&corpus.nodes, &corpus.rust_modules, crates);
    for edge in &mut corpus.edges {
        if let Some(path) = &edge.rust_use_path
            && let Some(id) = tree.imported_module(path, &edge.source_file)
        {
            edge.target = Arc::from(id);
        }
    }
}

struct ModuleTree<'c> {
    file_ids: HashMap<&'c str, &'c str>,
    node_counts: HashMap<&'c str, usize>,
    declared: HashSet<(&'c str, &'c str)>,
    libraries: HashMap<&'c str, Vec<&'c str>>,
    packages: BTreeSet<&'c str>,
    crates: &'c Crates,
}

struct Module<'c> {
    file: &'c str,
    submodules: String,
}

impl<'c> ModuleTree<'c> {
    fn new(nodes: &'c [Node], modules: &'c [RustModule], crates: &'c Crates) -> Self {
        let mut file_ids = HashMap::new();
        let mut node_counts: HashMap<&str, usize> = HashMap::new();
        let mut libraries: HashMap<&str, Vec<&str>> = HashMap::new();
        for node in nodes
            .iter()
            .filter(|node| node.source_file.ends_with(".rs"))
        {
            let file = node.source_file.as_ref();
            *node_counts.entry(file).or_default() += 1;
            if node.label.as_ref() == file_name(file) {
                file_ids.insert(file, node.id.as_ref());
                if let Some(package) = crates
                    .package(file)
                    .filter(|_| node.label.as_ref() == "lib.rs")
                {
                    libraries.entry(package).or_default().push(file);
                }
            }
        }
        Self {
            file_ids,
            node_counts,
            declared: modules
                .iter()
                .map(|module| (module.file.as_str(), module.name.as_str()))
                .collect(),
            libraries,
            packages: crates.packages(),
            crates,
        }
    }

    fn imported_module(&self, path: &RustUsePath, origin: &str) -> Option<&'c str> {
        if path.absolute {
            return None;
        }
        let origin = self.file(origin)?;
        let own = self.crates.package(origin);
        let root = path.root.as_str();
        let package = root.replace('-', "_");
        let modules = path.segments.get(1..)?;
        let relative = matches!(root, "crate" | "self" | "super");
        let Some(own) = own.filter(|_| relative || !self.packages.contains(package.as_str()))
        else {
            return if self.packages.contains(package.as_str()) && !relative {
                self.follow(self.library_module(&package, origin)?, modules)
            } else {
                self.unmanifested_module(root, modules, origin)
            };
        };
        match root {
            "super" => {
                let library = self.library(own, origin);
                self.follow(self.super_module(origin, library)?, modules)
            }
            "self" => self.follow(self_module(origin)?, modules),
            "crate" => self.follow(self.library_module(own, origin)?, modules),
            _ if self.declared.contains(&(origin, root)) => {
                self.follow(self_module(origin)?, &path.segments)
            }
            _ => None,
        }
    }

    fn file(&self, path: &str) -> Option<&'c str> {
        self.file_ids.get_key_value(path).map(|(file, _)| *file)
    }

    fn follow(&self, start: Module<'c>, modules: &[String]) -> Option<&'c str> {
        let mut current = start;
        for module in modules {
            if !self.declared.contains(&(current.file, module)) {
                return None;
            }
            let file = self.module_file(&current.submodules, module)?;
            let submodules = submodule_directory(file, &["mod.rs"])?;
            current = Module { file, submodules };
        }
        self.file_ids.get(current.file).copied()
    }

    fn module_file(&self, directory: &str, module: &str) -> Option<&'c str> {
        let flat = self.file(&join(directory, &format!("{module}.rs")));
        let nested = self.file(&join(directory, &format!("{module}/mod.rs")));
        match (flat, nested) {
            (Some(file), None) | (None, Some(file)) => Some(file),
            _ => None,
        }
    }

    fn library(&self, package: &str, origin: &'c str) -> Option<&'c str> {
        match self.libraries.get(package).map(Vec::as_slice) {
            Some([library]) => Some(library),
            _ => (file_name(origin) == "lib.rs" && self.crates.package(origin) == Some(package))
                .then_some(origin),
        }
    }

    fn library_module(&self, package: &str, origin: &'c str) -> Option<Module<'c>> {
        let file = self.library(package, origin)?;
        Some(Module {
            file,
            submodules: parent(file)?.to_owned(),
        })
    }

    fn super_module(&self, origin: &'c str, library: Option<&'c str>) -> Option<Module<'c>> {
        let library = library.filter(|library| *library != origin)?;
        let directory = parent(origin)?;
        let file = if parent(library) == Some(directory) {
            library
        } else {
            self.module_file(parent(directory)?, file_name(directory))?
        };
        let submodules = if file_name(origin) == "mod.rs" {
            parent(directory)?
        } else {
            directory
        };
        Some(Module {
            file,
            submodules: submodules.to_owned(),
        })
    }

    fn unmanifested_module(
        &self,
        root: &str,
        modules: &[String],
        origin: &'c str,
    ) -> Option<&'c str> {
        let mut directory = parent(origin);
        let library = loop {
            let candidate = directory?;
            if let Some(library) = self.file(&join(candidate, "lib.rs")) {
                break library;
            }
            directory = parent(candidate);
        };
        let start = match root {
            "super" => self.super_module(origin, Some(library))?,
            "self" => self_module(origin)?,
            _ => Module {
                file: library,
                submodules: parent(library)?.to_owned(),
            },
        };
        if modules.is_empty() {
            let alone = self.node_counts.get(library) == Some(&1);
            return self.file_ids.get(library).copied().filter(|_| alone);
        }
        self.follow(start, modules)
    }
}

fn self_module(origin: &str) -> Option<Module<'_>> {
    Some(Module {
        file: origin,
        submodules: submodule_directory(origin, &["lib.rs", "main.rs", "mod.rs"])?,
    })
}

fn submodule_directory(file: &str, directory_modules: &[&str]) -> Option<String> {
    let directory = parent(file)?;
    if directory_modules.contains(&file_name(file)) {
        Some(directory.to_owned())
    } else {
        Some(join(directory, rust_stem(file)?))
    }
}
