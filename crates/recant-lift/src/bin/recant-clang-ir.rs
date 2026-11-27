//! `recant-clang-ir DIR [--check]` (#869, PLAYBOOK §4)
//!
//! Writes or checks the committed C99/Clang LLVM IR fixtures under `DIR` via
//! [`recant_lift::clang_ir::run`]. With `--check`, writes nothing and fails if
//! any fixture marker/SHA-256 (or live clang-21 IR) has drifted.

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
