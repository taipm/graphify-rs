mod graph;

use std::env;
use std::ffi::OsString;
use std::path::Path;
use std::process::ExitCode;

const USAGE: &str = "usage: graphify-rs extract <dir>";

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
    let [command, dir] = args else {
        return Err(USAGE.to_owned());
    };
    if command != "extract" {
        return Err(format!("unknown command: {}\n{USAGE}", command.display()));
    }
    let root = Path::new(dir);
    if !root.is_dir() {
        return Err(format!("not a directory: {}\n{USAGE}", root.display()));
    }
    let path = graph::write_empty(root)
        .map_err(|error| format!("cannot write graph in {}: {error}", root.display()))?;
    println!("{}", path.display());
    Ok(())
}
