#![doc = "Drift guards between the CLI flag registry, the real parsers, the bash, zsh and fish completion scripts, and the generated man pages (#1667)."]

use crate::support::{Temp, recant};
use recant_cli::args_flags::{COMMANDS, flag_summary, flag_values};
use recant_cli::exit::Exit;
use std::path::PathBuf;
use std::process::Command;

const NO_FILES: [&str; 4] = ["laws", "editions", "doctor", "repl"];
const DIR_FLAGS: [(&str, &str); 4] = [
    ("fuzz", "--corpus"),
    ("doctor", "--project"),
    ("doc", "--out"),
    ("man", "--out"),
];

fn script(shell: &str) -> String {
    let r = recant(&["completions", shell]);
    assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""), "{shell}: {r:?}");
    r.out
}

fn block<'a>(text: &'a str, open: &str, close: &str) -> &'a str {
    let start = text
        .find(open)
        .unwrap_or_else(|| panic!("no `{open}` block"));
    let rest = &text[start..];
    let end = rest
        .find(close)
        .unwrap_or_else(|| panic!("`{open}` block is not closed"));
    &rest[..end]
}

fn bash_block<'a>(text: &'a str, cmd: &str) -> &'a str {
    block(text, &format!("\n    {cmd})\n"), "\n      ;;\n")
}

fn bash_value<'a>(text: &'a str, cmd: &str, flag: &str) -> &'a str {
    block(
        bash_block(text, cmd),
        &format!("\n        {flag})\n"),
        "\n          ;;\n",
    )
}

fn zsh_block<'a>(text: &'a str, cmd: &str) -> &'a str {
    block(text, &format!("\n        {cmd})\n"), "\n          ;;\n")
}

fn zsh_flag<'a>(text: &'a str, cmd: &str, flag: &str) -> &'a str {
    let needle = format!("'{flag}[");
    zsh_block(text, cmd)
        .lines()
        .find(|line| line.trim_start().starts_with(&needle))
        .unwrap_or_else(|| panic!("zsh `{cmd}` has no `{flag}`"))
}

fn fish_lines<'a>(text: &'a str, cmd: &str) -> Vec<&'a str> {
    let cond = format!("-n '__fish_seen_subcommand_from {cmd}'");
    text.lines().filter(|line| line.contains(&cond)).collect()
}

fn fish_flag<'a>(text: &'a str, cmd: &str, flag: &str) -> &'a str {
    let opt = format!(" -l {} ", flag.trim_start_matches('-'));
    fish_lines(text, cmd)
        .into_iter()
        .find(|line| line.contains(&opt))
        .unwrap_or_else(|| panic!("fish `{cmd}` has no `{flag}`"))
}

#[test]
fn every_registered_flag_has_a_dedicated_summary() {
    for spec in COMMANDS {
        for raw in spec.flags {
            let flag = raw.trim_end_matches('=');
            let summary = flag_summary(flag);
            assert!(
                !summary.is_empty() && summary != "Command option",
                "`{} {flag}` has no dedicated flag_summary",
                spec.name
            );
        }
    }
}

#[test]
fn engine_values_match_each_real_parser() {
    let mut seen = Vec::new();
    for spec in COMMANDS.iter().filter(|s| s.flags.contains(&"--engine=")) {
        let values = flag_values(spec.name, "--engine");
        let want: &[&str] = match spec.name {
            "repl" => &["mir", "emu"],
            "run" | "test" | "fuzz" | "bench" | "doc" => &["mir", "emu", "both"],
            other => panic!("`{other}` takes --engine: add its values to this test"),
        };
        assert_eq!(values, want, "{} --engine", spec.name);
        seen.push(spec.name);
    }
    assert_eq!(seen, ["test", "doc", "run", "fuzz", "bench", "repl"]);

    let both = recant(&["repl", "--engine", "both", "--commands", ""]);
    assert_eq!(both.code, Exit::Usage, "{both:?}");
    for engine in flag_values("repl", "--engine") {
        let r = recant(&["repl", "--engine", engine, "--commands", ""]);
        assert_ne!(r.code, Exit::Usage, "repl --engine {engine}: {r:?}");
    }
}

#[test]
fn lint_rule_values_cover_every_rule_the_parser_accepts() {
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/lang/examples/scoped/with_feistel.rc");
    let path = file.to_str().expect("UTF-8");
    for flag in ["--rule", "--exclude"] {
        let values = flag_values("lint", flag);
        let codes: Vec<&str> = values
            .iter()
            .copied()
            .filter(|v| v.starts_with("LINT-"))
            .collect();
        let names: Vec<&str> = values
            .iter()
            .copied()
            .filter(|v| !v.starts_with("LINT-"))
            .collect();
        assert_eq!(codes.len(), names.len(), "{flag}: one name per code");
        let want: Vec<String> = (1..=codes.len()).map(|n| format!("LINT-{n:03}")).collect();
        assert_eq!(codes, want, "{flag}: codes are contiguous from LINT-001");
        let mut unique = names.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), names.len(), "{flag}: duplicate rule name");

        let known = recant(&["lint", path, flag, &values.join(",")]);
        assert_ne!(known.code, Exit::Usage, "{flag}: {known:?}");
        assert!(!known.err.contains("unknown or empty rule"), "{known:?}");

        let next = format!("LINT-{:03}", codes.len() + 1);
        let unknown = recant(&["lint", path, flag, &next]);
        assert_eq!(unknown.code, Exit::Usage, "{flag} {next}: {unknown:?}");

        let summary = flag_summary(flag);
        let last = codes.last().expect("a lint rule");
        assert!(summary.contains(last), "{flag} summary must name {last}");
    }
}

#[test]
fn bash_completions_match_the_parsers() {
    let bash = script("bash");
    let file = Temp::with("completions-parity.bash", &bash);
    let checked = Command::new("bash")
        .arg("-n")
        .arg(file.path())
        .output()
        .expect("bash runs");
    assert!(
        checked.status.success() && checked.stderr.is_empty(),
        "bash -n failed:\n{}",
        String::from_utf8_lossy(&checked.stderr)
    );

    let engine = bash_value(&bash, "repl", "--engine");
    assert!(
        engine.contains("compgen -W \"mir emu\" --"),
        "bash repl --engine:\n{engine}"
    );
    assert!(
        bash_value(&bash, "run", "--engine").contains("compgen -W \"mir emu both\" --"),
        "bash run --engine"
    );
    for (cmd, flag) in DIR_FLAGS {
        let value = bash_value(&bash, cmd, flag);
        assert!(
            value.contains("compgen -d --") && !value.contains("compgen -f"),
            "bash {cmd} {flag}:\n{value}"
        );
    }
    assert!(
        bash_value(&bash, "bindgen", "--out").contains("compgen -f --"),
        "bash bindgen --out takes a file"
    );
    for cmd in NO_FILES {
        let body = bash_block(&bash, cmd);
        assert!(
            !body.ends_with("COMPREPLY=($(compgen -f -- \"$cur\"))"),
            "bash {cmd} must not complete positional files:\n{body}"
        );
    }
    assert!(
        bash_block(&bash, "run").ends_with("COMPREPLY=($(compgen -f -- \"$cur\"))"),
        "bash run completes positional files"
    );
    assert!(
        bash_value(&bash, "repl", "--load").contains("compgen -f --"),
        "bash repl --load takes a file"
    );
}

#[test]
fn zsh_completions_match_the_parsers() {
    let zsh = script("zsh");
    let engine = zsh_flag(&zsh, "repl", "--engine");
    assert!(
        engine.contains(":value:(mir emu)'"),
        "zsh repl --engine: {engine}"
    );
    assert!(
        zsh_flag(&zsh, "run", "--engine").contains(":value:(mir emu both)'"),
        "zsh run --engine"
    );
    for (cmd, flag) in DIR_FLAGS {
        let line = zsh_flag(&zsh, cmd, flag);
        assert!(
            line.contains(":dir:_directories'") && !line.contains("_files"),
            "zsh {cmd} {flag}: {line}"
        );
    }
    assert!(
        zsh_flag(&zsh, "bindgen", "--out").contains(":value:_files'"),
        "zsh bindgen --out takes a file"
    );
    for cmd in NO_FILES {
        let body = zsh_block(&zsh, cmd);
        assert!(
            !body.contains("'*:file:_files'"),
            "zsh {cmd} must not complete positional files:\n{body}"
        );
        assert!(
            !body.ends_with('\\'),
            "zsh {cmd} ends on a continuation:\n{body}"
        );
    }
    assert!(
        zsh_block(&zsh, "run").ends_with("'*:file:_files'"),
        "zsh run completes positional files"
    );
    assert!(
        zsh_flag(&zsh, "repl", "--load").contains(":value:_files'"),
        "zsh repl --load takes a file"
    );
}

#[test]
fn fish_completions_match_the_parsers() {
    let fish = script("fish");
    let engine = fish_flag(&fish, "repl", "--engine");
    assert!(
        engine.contains(" -x -a 'mir emu' "),
        "fish repl --engine: {engine}"
    );
    assert!(
        fish_flag(&fish, "run", "--engine").contains(" -x -a 'mir emu both' "),
        "fish run --engine"
    );
    for (cmd, flag) in DIR_FLAGS {
        let line = fish_flag(&fish, cmd, flag);
        assert!(
            line.contains(" -x -a '(__fish_complete_directories)' "),
            "fish {cmd} {flag}: {line}"
        );
    }
    assert!(
        !fish_flag(&fish, "bindgen", "--out").contains("__fish_complete_directories"),
        "fish bindgen --out takes a file"
    );
    for cmd in NO_FILES {
        let bare = format!("complete -c recant -f -n '__fish_seen_subcommand_from {cmd}'");
        assert!(
            fish.lines().any(|line| line == bare),
            "fish {cmd} must turn off positional file completion"
        );
    }
    for spec in COMMANDS {
        let bare = format!(
            "complete -c recant -f -n '__fish_seen_subcommand_from {}'",
            spec.name
        );
        let off = fish.lines().any(|line| line == bare);
        let choices_only = !spec.choices.is_empty();
        assert_eq!(
            off || choices_only,
            NO_FILES.contains(&spec.name) || choices_only,
            "fish {} positional files",
            spec.name
        );
    }
    let load = fish_flag(&fish, "repl", "--load");
    assert!(
        load.contains(" -r -F "),
        "fish repl --load keeps files: {load}"
    );
}

#[test]
fn recant_man_page_keeps_the_debugger_block_and_every_flag_summary() {
    let page = recant(&["man", "recant"]);
    assert_eq!((page.code, page.err.as_str()), (Exit::Ok, ""), "{page:?}");
    let text = page.out;
    assert!(
        text.contains(".SH DEBUGGER\n.nf\n"),
        "no .nf after DEBUGGER"
    );
    assert!(
        text.contains("\n.fi\n.SH EXIT STATUS\n"),
        "no .fi before EXIT STATUS"
    );
    assert!(
        !text.contains("Command option"),
        "fallback flag summary in man"
    );
    for (flag, summary) in [
        ("\\-\\-doc", "doc\\-tests in comments"),
        ("\\-\\-test", "doc\\-tests in documentation comments"),
        ("\\-\\-deny\\-missing\\-docs", "lacks doc comments"),
        ("\\-\\-save\\-baseline", "baseline JSON snapshot"),
        ("\\-\\-baseline", "saved recant.bench.v1 baseline"),
    ] {
        let label = [
            format!("\n.B {flag}\n"),
            format!("\n.BI {flag} \" VALUE\"\n"),
        ];
        let at = label
            .iter()
            .find_map(|l| text.find(l.as_str()).map(|i| i + l.len()))
            .unwrap_or_else(|| panic!("recant.1 has no entry for {flag}"));
        let line = text[at..].lines().next().unwrap_or_default();
        assert!(line.contains(summary), "recant.1 {flag}: {line}");
    }
    for spec in COMMANDS {
        for raw in spec.flags {
            let flag = raw.trim_end_matches('=').replace('-', "\\-");
            assert!(text.contains(&flag), "recant.1 missing `{flag}`");
        }
    }
}

#[test]
fn all_four_man_pages_render_without_groff_warnings() {
    let found = Command::new("groff").arg("--version").output();
    let installed = found.is_ok_and(|o| o.status.success());
    for tool in ["recant", "recant-emu", "recant-fmt", "recant-lsp"] {
        let page = recant(&["man", tool]);
        assert_eq!((page.code, page.err.as_str()), (Exit::Ok, ""), "{tool}");
        assert!(page.out.starts_with(".TH "), "{tool}: no .TH");
        if !installed {
            continue;
        }
        let file = Temp::with(&format!("{tool}.1"), &page.out);
        let ran = Command::new("groff")
            .args(["-man", "-ww", "-z"])
            .arg(file.path())
            .output()
            .expect("groff runs");
        assert!(
            ran.status.success() && ran.stderr.is_empty(),
            "groff -man -ww -z {tool}:\n{}",
            String::from_utf8_lossy(&ran.stderr)
        );
    }
}
