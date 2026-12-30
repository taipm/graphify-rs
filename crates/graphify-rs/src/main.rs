use std::env;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use graphify_rs::{discover, extract_graph_in, graph};

const USAGE: &str =
    "usage: graphify-rs <extract|update> <dir> [--out <output_dir>] [--experimental-ts]";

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
    let mut command = None;
    let mut dir = None;
    let mut out = None;
    let mut experimental_ts = env_experimental_ts();
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        if arg == "--experimental-ts" {
            experimental_ts = true;
        } else if arg == "--out" {
            index += 1;
            let Some(path) = args.get(index) else {
                return Err(USAGE.to_owned());
            };
            out = Some(path);
        } else if command.is_none() {
            command = Some(arg);
        } else if dir.is_none() {
            dir = Some(arg);
        } else {
            return Err(USAGE.to_owned());
        }
        index += 1;
    }
    let (Some(command), Some(dir)) = (command, dir) else {
        return Err(USAGE.to_owned());
    };
    if command != "extract" && command != "update" {
        return Err(format!("unknown command: {}\n{USAGE}", command.display()));
    }
    let root = Path::new(dir);
    if !root.is_dir() {
        return Err(format!("not a directory: {}\n{USAGE}", root.display()));
    }
    let out_dir = out.map_or_else(|| root.join("graphify-out"), PathBuf::from);

    graphify_rs::set_experimental_ts(experimental_ts);
    let discovery = discover::discover_with(root, experimental_ts);
    let extracted = extract_graph_in(root, &discovery.files, &out_dir);
    for warning in discovery.warnings.iter().chain(&extracted.warnings) {
        eprintln!("warning: {warning}");
    }
    let path = graph::write(&out_dir, &extracted.graph)
        .map_err(|error| format!("cannot write graph in {}: {error}", out_dir.display()))?;
    println!("{}", path.display());
    Ok(())
}

fn env_experimental_ts() -> bool {
    env::var("GRAPHIFY_RS_EXPERIMENTAL_TS").is_ok_and(|value| value == "1")
}
