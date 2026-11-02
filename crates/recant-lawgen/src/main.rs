//! `recant-lawgen SPEC.bend DEFS.bend DEFS_PROOF.bend [--check]`
//!
//! Writes the definition laws of SPEC.bend to DEFS.bend and their proofs to
//! DEFS_PROOF.bend (paths relative to the current directory). With `--check`
//! it writes nothing and fails if either file differs from what it would
//! write.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let check = args.iter().any(|a| a == "--check");
    let files: Vec<&String> = args.iter().filter(|a| *a != "--check").collect();
    let [spec, defs, proof] = files[..] else {
        eprintln!("usage: recant-lawgen SPEC.bend DEFS.bend DEFS_PROOF.bend [--check]");
        return ExitCode::from(2);
    };
    let src = match std::fs::read_to_string(spec) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{spec}: {e}");
            return ExitCode::from(2);
        }
    };
    let file = |p: &str| {
        std::path::Path::new(p)
            .file_name()
            .map_or(p.to_string(), |f| f.to_string_lossy().into_owned())
    };
    let g = match recant_lawgen::generate(&src, "I", "Defs", &["main"]) {
        Ok(g) => g,
        Err(e) => {
            eprintln!("{spec}: {e}");
            return ExitCode::from(2);
        }
    };
    let marker = format!("GENERATED from {spec} by crates/recant-lawgen; do not edit");
    let defs_text = format!(
        "# {marker}\n#\n# The definition laws of {s}: one equation per case of every definition, so a\n# change to {s} that changes what a definition does fails a law.\n\nimport Base\nimport ./{s} as I\n\n{}",
        g.laws,
        s = file(spec)
    );
    let proof_text = format!(
        "# {marker}\n#\n# Proofs of {d}: every equation holds by evaluation.\n\nimport Base\nimport ./{s} as I\nimport ./{d} as Defs\n\n{}",
        g.proofs,
        s = file(spec),
        d = file(defs)
    );
    let mut stale = false;
    for (path, text) in [(defs, &defs_text), (proof, &proof_text)] {
        if check {
            if std::fs::read_to_string(path).ok().as_deref() != Some(text.as_str()) {
                eprintln!("{path} is stale: run scripts/generate/all.sh");
                stale = true;
            }
        } else if let Err(e) = std::fs::write(path, text) {
            eprintln!("{path}: {e}");
            return ExitCode::from(2);
        }
    }
    if stale {
        return ExitCode::from(1);
    }
    if !check {
        println!("{} definition laws from {spec}", g.count);
    }
    ExitCode::SUCCESS
}
