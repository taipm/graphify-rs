use std::env;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use graphify_rs::{discover, extract_graph_in, graph};

const USAGE: &str = "usage: graphify-rs <extract|update> <dir> [--out <output_dir>]";

fn main() -> ExitCode {
    let args: Vec<OsString> = env::args_os().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[OsString]) -> Result<(), String> {
    let (command, dir, out) = match args {
        [command, dir] => (command, dir, None),
        [command, dir, flag, out] if flag == "--out" => (command, dir, Some(out)),
        _ => return Err(USAGE.to_owned()),
    };
    if command != "extract" && command != "update" {
        return Err(format!("unknown command: {}\n{USAGE}", command.display()));
    }
    let root = Path::new(dir);
    if !root.is_dir() {
        return Err(format!("not a directory: {}\n{USAGE}", root.display()));
    }
    let out_dir = out.map_or_else(|| root.join("graphify-out"), PathBuf::from);

    let discovery = discover::discover(root);
    let extracted = extract_graph_in(root, &discovery.files, &out_dir);
    for warning in discovery.warnings.iter().chain(&extracted.warnings) {
        eprintln!("warning: {warning}");
    }
    let path = graph::write(&out_dir, &extracted.graph)
        .map_err(|error| format!("cannot write graph in {}: {error}", out_dir.display()))?;
    println!("{}", path.display());
    Ok(())
}
