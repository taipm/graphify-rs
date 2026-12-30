use crate::discover::SourceFile;
use crate::ids::{file_stem, make_id};
use crate::schema::{FileExtraction, FileType, Node, Origin};

pub fn extract_file(file: &SourceFile) -> FileExtraction {
    let name = file.path.rsplit('/').next().unwrap_or(&file.path);
    let node = Node {
        id: make_id(&[&file_stem(&file.path)]),
        label: name.to_owned(),
        file_type: FileType::Code,
        source_file: file.path.clone(),
        source_location: Some("L1".to_owned()),
        origin: Some(Origin::Ast),
        ..Node::default()
    };
    FileExtraction {
        nodes: vec![node],
        ..FileExtraction::default()
    }
}
