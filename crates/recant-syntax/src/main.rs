//! `recant-syntax [--json] [--print | --core] FILE.rc...`
//!
//! Parses and checks each file. Its diagnostics go to standard error as
//! `FILE:LINE:COL: ID NAME: MESSAGE`; with `--json`, standard output gets
//! one line per file instead, `{"file": FILE, "diagnostics": [...]}`, with
//! the objects of `recant_syntax::render::json` (an empty list for a clean
//! file). `--print` also prints each program back as source; `--core`
//! prints it as core.bend terms (the procedure table, then `main`). Exits 1
//! if any file has a diagnostic, 2 on a usage or read error.

use recant_syntax::render::{human_all, json_all, string};
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |f: &str| args.iter().any(|a| a == f);
    let (json, print, core) = (flag("--json"), flag("--print"), flag("--core"));
    let files: Vec<&String> = args.iter().filter(|a| !a.starts_with("--")).collect();
    let unknown = args
        .iter()
        .any(|a| a.starts_with("--") && !["--json", "--print", "--core"].contains(&a.as_str()));
    if files.is_empty() || unknown {
        eprintln!("usage: recant-syntax [--json] [--print | --core] FILE.rc...");
        return ExitCode::from(2);
    }
    let mut failed = false;
    for f in files {
        let src = match std::fs::read_to_string(f) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("{f}: {e}");
                return ExitCode::from(2);
            }
        };
        let checked = recant_syntax::parse_file_checked(std::path::Path::new(f), &src);
        let lowered = checked
            .as_ref()
            .map(|p| (p, recant_syntax::lower::lower(p)));
        let ds = match lowered {
            Ok((p, Ok(terms))) => {
                if print {
                    print!("{}", recant_syntax::print::print(p));
                }
                if core {
                    println!("{}\n{}", terms.procs, terms.prog);
                }
                Vec::new()
            }
            Ok((_, Err(ds))) => ds,
            Err(ds) => ds.clone(),
        };
        failed |= !ds.is_empty();
        if json {
            let list = json_all(&ds, &src).replace('\n', "");
            println!("{{\"file\":{},\"diagnostics\":{list}}}", string(f));
        } else {
            for line in human_all(&ds, &src).lines() {
                eprintln!("{f}:{line}");
            }
        }
    }
    if failed {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}
