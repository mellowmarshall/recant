//! `recant-codes OUT.md [--check]`
//!
//! Writes the diagnostic code table (`recant_syntax::diag::CODES`) to
//! OUT.md (spec/lang/DIAGNOSTICS.md) as Markdown. With `--check` it writes
//! nothing and fails if OUT.md differs from what it would write.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let check = args.iter().any(|a| a == "--check");
    let files: Vec<&String> = args.iter().filter(|a| *a != "--check").collect();
    let [out] = files[..] else {
        eprintln!("usage: recant-codes OUT.md [--check]");
        return ExitCode::from(2);
    };
    let text = recant_syntax::render::codes_markdown();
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
