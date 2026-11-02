//! `recant-syntax [--print | --core] FILE.rc...`
//!
//! Parses and checks each file and prints its diagnostics as
//! `FILE:LINE:COL: CODE: MESSAGE`. `--print` also prints each program back
//! as source; `--core` prints it as core.bend terms (the procedure table,
//! then `main`). Exits 1 if any file has a diagnostic.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let print = args.iter().any(|a| a == "--print");
    let core = args.iter().any(|a| a == "--core");
    let files: Vec<&String> = args.iter().filter(|a| !a.starts_with("--")).collect();
    if files.is_empty() {
        eprintln!("usage: recant-syntax [--print | --core] FILE.rc...");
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
        let p = recant_syntax::parse(&src).map_err(|d| vec![d]);
        let lowered = p
            .as_ref()
            .map_err(Clone::clone)
            .and_then(recant_syntax::lower::lower);
        match (p, lowered) {
            (Ok(p), Ok(terms)) => {
                if print {
                    print!("{}", recant_syntax::print::print(&p));
                }
                if core {
                    println!("{}\n{}", terms.procs, terms.prog);
                }
            }
            (_, Err(ds)) => {
                failed = true;
                for d in ds {
                    eprintln!("{f}:{d}");
                }
            }
            (Err(_), Ok(_)) => failed = true,
        }
    }
    if failed {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}
