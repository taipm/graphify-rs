// Ported from graphify/extract.py:14966-14979 and graphify/extractors/resolution.py:4740-4772

use std::path::Path;

use crate::resolve::{ts_collapse, ts_members};
use crate::schema::FileExtraction;

pub fn resolve(root: &Path, corpus: &mut FileExtraction) {
    ts_members::resolve(root, corpus);
    ts_collapse::collapse(corpus);
}
