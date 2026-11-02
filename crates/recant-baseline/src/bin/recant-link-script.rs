//! `recant-link-script OUT [--check]`
//!
//! Writes the firmware's link script (`recant_baseline::workload::link_script`,
//! from the shared memory map) to OUT. With `--check` it writes nothing and
//! fails if OUT differs from what it would write.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let check = args.iter().any(|a| a == "--check");
    let files: Vec<&String> = args.iter().filter(|a| *a != "--check").collect();
    let [out] = files[..] else {
        eprintln!("usage: recant-link-script OUT [--check]");
        return ExitCode::from(2);
    };
    let text = recant_baseline::workload::link_script();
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
