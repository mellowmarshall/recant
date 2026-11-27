//! `recant-clang-ir DIR [--check]` (#869, #873, #883, PLAYBOOK §4)
//!
//! Writes or checks the committed C99/Clang LLVM IR (`.ll`) and native compiled
//! golden TSV (`*_golden.tsv`) fixtures under `DIR` via
//! [`recant_lift::clang_ir::run`]. Unconditionally requires exact pinned
//! `Ubuntu clang version 21.1.8 (6ubuntu1)`. With `--check`, writes nothing and
//! fails if clang is absent/unpinned or any fixture has drifted.

use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let check = args.iter().any(|a| a == "--check");
    let dirs: Vec<&String> = args.iter().filter(|a| *a != "--check").collect();
    let [dir] = dirs[..] else {
        eprintln!("usage: recant-clang-ir DIR [--check]");
        return ExitCode::from(2);
    };
    match recant_lift::clang_ir::run(Path::new(dir), check) {
        Ok(()) => ExitCode::SUCCESS,
        Err((code, errors)) => {
            for e in errors {
                eprintln!("{e}");
            }
            ExitCode::from(code)
        }
    }
}
