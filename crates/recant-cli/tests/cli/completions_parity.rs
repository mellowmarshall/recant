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
const FILE_FLAGS: [&str; 14] = [
    "-o",
    "--out",
    "--budgets",
    "--params",
    "--vectors",
    "--load",
    "--script",
    "--stdin-filepath",
    "--cmos-rv32",
    "--baseline",
    "--save-baseline",
    "--emit-rc",
    "--verify-ort",
    "--against",
];
const FREE_FLAGS: [&str; 23] = [
    "--commands",
    "--cmos-ops",
    "--fuel",
    "--budget",
    "--steps",
    "--msize",
    "--trace-limit",
    "--iterations",
    "--warmup",
    "--seed",
    "--max-steps",
    "--max-attempts",
    "--max-events",
    "--max-regression-pct",
    "--row",
    "--name",
    "--proc",
    "--lift",
    "--filter",
    "--set",
    "--store",
    "--input",
    "--replay",
];

#[doc = "What the value of a value-taking flag must complete to."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Choices,
    Dir,
    File,
    Free,
}

#[doc = "The kind the tables above give `cmd flag`; a flag in no table fails the test."]
fn kind(cmd: &str, flag: &str) -> Kind {
    if !flag_values(cmd, flag).is_empty() {
        Kind::Choices
    } else if DIR_FLAGS.contains(&(cmd, flag)) {
        Kind::Dir
    } else if FILE_FLAGS.contains(&flag) {
        Kind::File
    } else if FREE_FLAGS.contains(&flag) {
        Kind::Free
    } else {
        panic!("`{cmd} {flag}` takes a value: add it to DIR_FLAGS, FILE_FLAGS or FREE_FLAGS")
    }
}

#[doc = "Every value-taking flag of every command, with its kind."]
fn value_flags() -> Vec<(&'static str, &'static str, Kind)> {
    let mut out = Vec::new();
    for spec in COMMANDS {
        for flag in spec.flags.iter().filter_map(|raw| raw.strip_suffix('=')) {
            out.push((spec.name, flag, kind(spec.name, flag)));
        }
    }
    out
}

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
    let opt = match flag.strip_prefix("--") {
        Some(long) => format!(" -l {long} "),
        None => format!(" -s {} ", flag.trim_start_matches('-')),
    };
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
            "run" | "test" => &["mir", "emu", "both", "native"],
            "bench" => &["mir", "emu", "both", "native"],
            "fuzz" | "doc" => &["mir", "emu", "both"],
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
        let (codes, names): (Vec<&str>, Vec<&str>) =
            values.iter().copied().partition(|v| v.starts_with("LINT-"));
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
fn every_value_flag_has_an_explicit_kind() {
    let flags = value_flags();
    for table in [&FILE_FLAGS[..], &FREE_FLAGS[..]] {
        for name in table {
            assert!(
                flags.iter().any(|(_, flag, _)| flag == name),
                "`{name}` is classified but no command takes it"
            );
        }
    }
    for (cmd, flag) in DIR_FLAGS {
        assert!(
            flags.contains(&(cmd, flag, Kind::Dir)),
            "`{cmd} {flag}` is not a directory flag"
        );
    }
    for kind in [Kind::Dir, Kind::File, Kind::Free] {
        assert!(flags.iter().any(|(_, _, k)| *k == kind), "no {kind:?} flag");
    }
    assert_eq!(kind("repl", "--load"), Kind::File);
    assert_eq!(kind("bindgen", "--out"), Kind::File);
    assert_eq!(kind("mir", "-o"), Kind::File);
    assert_eq!(kind("repl", "--commands"), Kind::Free);
    assert_eq!(kind("profile", "--cmos-ops"), Kind::Free);
    assert_eq!(kind("profile", "--cmos-rv32"), Kind::File);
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
    assert!(
        bash.ends_with("\ncomplete -F _recant_completions recant\n")
            && !bash.contains("-o default"),
        "bash must register without the -o default file name fallback"
    );
    let lines: Vec<&str> = bash.lines().collect();
    let paths = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line.contains("compgen -f") || line.contains("compgen -d"));
    for (at, line) in paths {
        assert_eq!(
            lines[at - 1].trim_start(),
            "compopt -o filenames 2>/dev/null || true",
            "no compopt before `{line}`"
        );
    }
    for (cmd, flag, kind) in value_flags() {
        let value = bash_value(&bash, cmd, flag);
        let want = match kind {
            Kind::Choices => format!("compgen -W \"{}\" --", flag_values(cmd, flag).join(" ")),
            Kind::Dir => "compgen -d --".into(),
            Kind::File => "compgen -f --".into(),
            Kind::Free => "COMPREPLY=()".into(),
        };
        assert!(
            value.contains(&want) && (kind != Kind::Free || !value.contains("compgen")),
            "bash {cmd} {flag}:\n{value}"
        );
    }
    for spec in COMMANDS {
        let files = bash_block(&bash, spec.name).ends_with("COMPREPLY=($(compgen -f -- \"$cur\"))");
        let want = spec.choices.is_empty() && !NO_FILES.contains(&spec.name);
        assert_eq!(files, want, "bash {} positional files", spec.name);
    }
}

#[test]
fn bash_completions_answer_live_probes() {
    let file = Temp::with("completions-live.bash", &script("bash"));
    let dir = Temp::new("completions-live");
    std::fs::create_dir_all(dir.path().join("sub")).expect("probe directory");
    std::fs::write(dir.path().join("a.rc"), "").expect("probe file");
    let flags = value_flags();
    let mut probes: Vec<(String, Vec<&str>)> = Vec::new();
    for cmd in NO_FILES {
        probes.push((cmd.to_string(), Vec::new()));
    }
    for cmd in ["completions", "man"] {
        let spec = COMMANDS.iter().find(|s| s.name == cmd).expect("registered");
        probes.push((cmd.to_string(), spec.choices.to_vec()));
    }
    probes.push(("check".into(), vec!["a.rc", "sub"]));
    for (cmd, flag, kind) in &flags {
        let want = match kind {
            Kind::Choices => flag_values(cmd, flag).to_vec(),
            Kind::Dir => vec!["sub"],
            Kind::File => vec!["a.rc", "sub"],
            Kind::Free => Vec::new(),
        };
        probes.push((format!("{cmd} {flag}"), want));
    }
    let mut body = String::from(
        "source \"$1\" || exit 1\ncd \"$2\" || exit 1\ncomplete -p recant\n\
         probe() {\n  COMP_WORDS=(recant \"$@\" \"\")\n  COMP_CWORD=$((${#COMP_WORDS[@]} - 1))\n\
         \x20 COMPREPLY=()\n  _recant_completions\n  printf '%s|%s\\n' \"$*\" \"${COMPREPLY[*]}\"\n}\n",
    );
    for (words, _) in &probes {
        body += &format!("probe {words}\n");
    }
    let ran = Command::new("bash")
        .args(["--noprofile", "--norc", "-c", &body, "probe"])
        .arg(file.path())
        .arg(dir.path())
        .output()
        .expect("bash runs");
    std::fs::remove_dir_all(dir.path()).expect("probe directory is removed");
    let out = String::from_utf8(ran.stdout).expect("UTF-8");
    assert!(
        ran.status.success() && ran.stderr.is_empty(),
        "bash probes failed:\n{out}\n{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    let mut got = out.lines();
    assert_eq!(got.next(), Some("complete -F _recant_completions recant"));
    for (words, want) in &probes {
        let line = got
            .next()
            .unwrap_or_else(|| panic!("no answer for `{words}`"));
        let (asked, reply) = line.split_once('|').expect("probe line");
        assert_eq!(asked, words, "probe order");
        let mut reply: Vec<&str> = reply.split_whitespace().collect();
        let mut want = want.clone();
        reply.sort_unstable();
        want.sort_unstable();
        assert_eq!(reply, want, "bash `recant {words} <TAB>`");
    }
    assert_eq!(got.next(), None, "one answer per probe");
    for free in [
        ("repl", "--commands"),
        ("run", "--fuel"),
        ("test", "--filter"),
        ("fuzz", "--seed"),
        ("fuzz", "--replay"),
        ("bench", "--iterations"),
    ] {
        assert!(
            flags.contains(&(free.0, free.1, Kind::Free)),
            "{free:?} must stay a free value"
        );
    }
}

#[test]
fn zsh_completions_match_the_parsers() {
    let zsh = script("zsh");
    for (cmd, flag, kind) in value_flags() {
        let line = zsh_flag(&zsh, cmd, flag);
        let want = match kind {
            Kind::Choices => format!(":value:({})'", flag_values(cmd, flag).join(" ")),
            Kind::Dir => ":dir:_directories'".into(),
            Kind::File => ":value:_files'".into(),
            Kind::Free if flag == "--commands" => "]:commands:'".into(),
            Kind::Free => "]:value:'".into(),
        };
        let line = line.trim_end_matches(" \\");
        assert!(line.ends_with(&want), "zsh {cmd} {flag}: {line}");
        assert_eq!(
            line.contains("_files"),
            kind == Kind::File,
            "zsh {cmd} {flag}"
        );
        assert_eq!(
            line.contains("_directories"),
            kind == Kind::Dir,
            "zsh {cmd} {flag}"
        );
    }
    for spec in COMMANDS {
        let body = zsh_block(&zsh, spec.name);
        let want = spec.choices.is_empty() && !NO_FILES.contains(&spec.name);
        assert_eq!(
            body.ends_with("'*:file:_files'"),
            want,
            "zsh {} positional files:\n{body}",
            spec.name
        );
        assert!(
            !body.ends_with('\\'),
            "zsh {} ends on a continuation:\n{body}",
            spec.name
        );
    }
}

#[test]
fn fish_completions_match_the_parsers() {
    let fish = script("fish");
    for spec in COMMANDS {
        let bare = format!(
            "complete -c recant -f -n '__fish_seen_subcommand_from {}'",
            spec.name
        );
        let off = fish.lines().any(|line| line == bare);
        assert_eq!(
            off,
            NO_FILES.contains(&spec.name),
            "fish {} positional files",
            spec.name
        );
    }
    for (cmd, flag, kind) in value_flags() {
        let line = fish_flag(&fish, cmd, flag);
        let files = if NO_FILES.contains(&cmd) {
            " -r -F -d '"
        } else {
            " -r -d '"
        };
        let want = match kind {
            Kind::Choices => format!(" -x -a '{}' -d '", flag_values(cmd, flag).join(" ")),
            Kind::Dir => " -x -a '(__fish_complete_directories)' -d '".into(),
            Kind::File => files.into(),
            Kind::Free => " -r -f -d '".into(),
        };
        assert!(line.contains(&want), "fish {cmd} {flag}: {line}");
        assert_eq!(
            line.contains(" -x ") || line.contains(" -f "),
            kind != Kind::File,
            "fish {cmd} {flag}"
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
