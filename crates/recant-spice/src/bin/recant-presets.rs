//! `recant-presets LIB OUT.rs [--check]`
//!
//! Writes the ASAP7 node-preset values read from the Liberty file LIB to
//! OUT.rs (paths relative to the current directory). With `--check` it
//! writes nothing and fails if OUT.rs differs from what it would write.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let check = args.iter().any(|a| a == "--check");
    let files: Vec<&String> = args.iter().filter(|a| *a != "--check").collect();
    let [lib, out] = files[..] else {
        eprintln!("usage: recant-presets LIB OUT.rs [--check]");
        return ExitCode::from(2);
    };
    let text = match std::fs::read_to_string(lib)
        .map_err(|e| e.to_string())
        .and_then(|s| recant_spice::presets::asap7_source(&s, lib))
    {
        Ok(t) => t,
        Err(e) => {
            eprintln!("{lib}: {e}");
            return ExitCode::from(2);
        }
    };
    if check {
        if std::fs::read_to_string(out).ok().as_deref() != Some(text.as_str()) {
            eprintln!("{out} is stale: run scripts/generate/all.sh");
            return ExitCode::FAILURE;
        }
    } else if let Err(e) = std::fs::write(out, text) {
        eprintln!("{out}: {e}");
        return ExitCode::from(2);
    }
    ExitCode::SUCCESS
}
