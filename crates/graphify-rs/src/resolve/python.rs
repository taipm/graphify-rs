// Ported from graphify/extract.py:14962-14973, graphify/extract.py:15586-15591
// and graphify/extract.py:16817-16824 and graphify/extractors/resolution.py:4740-4772

use std::path::Path;

use crate::resolve::{py_calls, py_collapse, py_imports, py_members};
use crate::schema::FileExtraction;

pub fn resolve(_root: &Path, corpus: &mut FileExtraction) {
    let started = std::time::Instant::now();
    py_calls::redirect_constructors(corpus);
    crate::resolve::ts_ops::phase("py_redirect", started);
    let started = std::time::Instant::now();
    py_members::resolve(corpus);
    crate::resolve::ts_ops::phase("py_members", started);
    corpus
        .edges
        .retain(|edge| !edge.python_body_import || edge.python_import.is_none());
    let started = std::time::Instant::now();
    py_imports::finish(corpus);
    crate::resolve::ts_ops::phase("py_finish", started);
    let started = std::time::Instant::now();
    py_collapse::collapse(corpus);
    crate::resolve::ts_ops::phase("py_collapse", started);
}
