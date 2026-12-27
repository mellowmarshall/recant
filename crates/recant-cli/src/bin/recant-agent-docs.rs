#![doc = "Generator binary `recant-agent-docs [SKILL.md llms.txt] [--check]` for root agent onboarding docs."]

use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let check = args.iter().any(|a| a == "--check");
    let files: Vec<_> = args
        .iter()
        .map(String::as_str)
        .filter(|a| *a != "--check")
        .collect();
    let (skill_out, llms_out) = match files.as_slice() {
        [] => ("SKILL.md", "llms.txt"),
        [skill, llms] => (*skill, *llms),
        _ => {
            eprintln!("usage: recant-agent-docs [SKILL.md llms.txt] [--check]");
            return ExitCode::from(2);
        }
    };
    let root = Path::new(".");
    let skill = match recant_cli::agent_docs::render_skill_md(root) {
        Ok(text) => text,
        Err(e) => {
            eprintln!("recant-agent-docs: {e}");
            return ExitCode::from(2);
        }
    };
    let llms = match recant_cli::agent_docs::render_llms_txt(root) {
        Ok(text) => text,
        Err(e) => {
            eprintln!("recant-agent-docs: {e}");
            return ExitCode::from(2);
        }
    };
    if check {
        let mut stale = false;
        for (out, expected) in [(skill_out, &skill), (llms_out, &llms)] {
            if std::fs::read_to_string(out).ok().as_deref() != Some(expected.as_str()) {
                eprintln!("{out} is stale: run scripts/generate/all.sh");
                stale = true;
            }
        }
        return if stale {
            ExitCode::from(1)
        } else {
            ExitCode::SUCCESS
        };
    }
    for (out, content) in [(skill_out, &skill), (llms_out, &llms)] {
        if let Err(e) = std::fs::write(out, content) {
            eprintln!("{out}: {e}");
            return ExitCode::from(2);
        }
    }
    ExitCode::SUCCESS
}
