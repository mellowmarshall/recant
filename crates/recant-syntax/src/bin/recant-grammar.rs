//! `recant-grammar GRAMMAR.ebnf OUT.rs [--check]`
//!
//! Writes the grammar tables of GRAMMAR.ebnf to OUT.rs (paths relative to the
//! current directory). With `--check` it writes nothing and fails if OUT.rs
//! differs from what it would write.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let check = args.iter().any(|a| a == "--check");
    let files: Vec<&String> = args.iter().filter(|a| *a != "--check").collect();
    let (grammar, out) = match files.as_slice() {
        [] => (
            "spec/lang/grammar.ebnf",
            "crates/recant-syntax/src/grammar.rs",
        ),
        [grammar, out] => (grammar.as_str(), out.as_str()),
        _ => {
            eprintln!("usage: recant-grammar [GRAMMAR.ebnf OUT.rs] [--check]");
            return ExitCode::from(2);
        }
    };
    let src = match std::fs::read_to_string(grammar) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{grammar}: {e}");
            return ExitCode::from(2);
        }
    };
    let text = match recant_syntax::tablegen::generate(&src, grammar) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("{grammar}: {e}");
            return ExitCode::from(2);
        }
    };
    if check {
        if std::fs::read_to_string(out).ok().as_deref() != Some(text.as_str()) {
            eprintln!("{out} is stale: run scripts/generate/all.sh");
            return ExitCode::from(1);
        }
    } else if let Err(e) = std::fs::write(out, text) {
        eprintln!("{out}: {e}");
        return ExitCode::from(2);
    }
    ExitCode::SUCCESS
}
