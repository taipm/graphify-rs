use std::fs;
use std::path::Path;

use crate::blood;
use crate::discover::{Language, SourceFile};
use crate::python;
use crate::rust;
use crate::schema::FileExtraction;
use crate::swift;
use crate::typescript;

pub fn extract_file(root: &Path, file: &SourceFile) -> Result<FileExtraction, String> {
    match file.language {
        Language::Rust => fs::read_to_string(root.join(&file.path))
            .map_err(|error| error.to_string())
            .and_then(|source| rust::extract(&file.path, &source))
            .map_err(|error| format!("skipped {}: {error}", file.path)),
        Language::Python => fs::read_to_string(root.join(&file.path))
            .map_err(|error| error.to_string())
            .and_then(|source| python::extract(root, &file.path, &source))
            .map_err(|error| format!("skipped {}: {error}", file.path)),
        Language::Blood => fs::read_to_string(root.join(&file.path))
            .map_err(|error| error.to_string())
            .and_then(|source| blood::extract(&file.path, &source))
            .map_err(|error| format!("skipped {}: {error}", file.path)),
        Language::Swift => fs::read_to_string(root.join(&file.path))
            .map_err(|error| error.to_string())
            .and_then(|source| swift::extract(&file.path, &source))
            .map_err(|error| format!("skipped {}: {error}", file.path)),
        Language::TypeScript => fs::read_to_string(root.join(&file.path))
            .map_err(|error| error.to_string())
            .and_then(|source| typescript::extract(root, &file.path, &source))
            .map_err(|error| format!("skipped {}: {error}", file.path)),
        Language::Config => fs::read_to_string(root.join(&file.path))
            .map_err(|error| error.to_string())
            .and_then(|source| typescript::extract_config(&file.path, &source))
            .map_err(|error| format!("skipped {}: {error}", file.path)),
    }
}
