// Ported from graphify/export.py:658-710 and graphify/paths.py:195-250

use std::fs::{self, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process;

use crate::schema::GraphJson;

pub fn write(out_dir: &Path, graph: &GraphJson) -> io::Result<PathBuf> {
    let out_dir: PathBuf = out_dir.components().collect();
    let path = out_dir.join("graph.json");
    if out_dir.is_symlink() || path.is_symlink() {
        return Err(io::Error::other("refusing to write through a symlink"));
    }
    fs::create_dir_all(&out_dir)?;

    let temp = out_dir.join(format!(".graph.json.{}.tmp", process::id()));
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)?;
    let written = write_json(BufWriter::new(file), graph).and_then(|()| fs::rename(&temp, &path));
    if let Err(error) = written {
        return Err(match fs::remove_file(&temp) {
            Ok(()) => error,
            Err(cleanup) => io::Error::new(
                error.kind(),
                format!("{error}; cannot remove {}: {cleanup}", temp.display()),
            ),
        });
    }
    Ok(path)
}

fn write_json(mut writer: impl Write, graph: &GraphJson) -> io::Result<()> {
    serde_json::to_writer(&mut writer, graph)?;
    writer.write_all(b"\n")?;
    writer.flush()
}
