use crate::discover::Language;

pub fn parent(path: &str) -> Option<&str> {
    match path.rsplit_once('/') {
        Some((parent, _)) => Some(parent),
        None if path.is_empty() => None,
        None => Some(""),
    }
}

pub fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

pub fn join(directory: &str, name: &str) -> String {
    if directory.is_empty() {
        name.to_owned()
    } else {
        format!("{directory}/{name}")
    }
}

pub fn rust_stem(path: &str) -> Option<&str> {
    file_name(path).strip_suffix(".rs")
}

pub fn language(path: &str) -> Option<Language> {
    if path.ends_with(".rs") {
        Some(Language::Rust)
    } else if path.ends_with(".py") || path.ends_with(".pyi") {
        Some(Language::Python)
    } else if path.ends_with(".blood") {
        Some(Language::Blood)
    } else if path.ends_with(".swift") {
        Some(Language::Swift)
    } else if path.ends_with(".ts")
        || path.ends_with(".tsx")
        || path.ends_with(".mts")
        || path.ends_with(".cts")
    {
        Some(Language::TypeScript)
    } else {
        None
    }
}
