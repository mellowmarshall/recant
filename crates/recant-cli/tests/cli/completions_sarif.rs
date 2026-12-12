//! End-to-end verification of `recant completions`, `recant man`, and
//! `--format sarif` on `recant check` and `recant test` using the real binary.

use crate::support::{Ran, Temp, example, examples_dir, recant, recant_in};
use recant_cli::args_flags::COMMANDS;
use recant_cli::exit::Exit;
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

const SARIF_CHECK_PREFIX: &str = r#"import json, sys
doc = json.loads(sys.argv[1])
assert doc['$schema'] == 'https://json.schemastore.org/sarif-2.1.0.json'
assert doc['version'] == '2.1.0'
assert isinstance(doc['runs'], list) and len(doc['runs']) == 1
run = doc['runs'][0]
driver = run['tool']['driver']
assert driver['name'] == 'recant'
rules = {r['id']: r for r in driver['rules']}
for prefix in ('R-LEX-', 'R-SYN-', 'R-WF-', 'R-CHG-', 'R-SEC-', 'R-NRG-'):
    assert any(k.startswith(prefix) for k in rules), prefix
all_tags = {t for r in rules.values() for t in r['properties']['tags']}
for n in (1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 12):
    assert f'L{n}' in all_tags, f'missing L{n}'
for rule in rules.values():
    assert rule['help']['text'], rule['id']
results = run['results']
for res in results:
    assert res['ruleId'] in rules, res['ruleId']
    assert res['level'] in ('error', 'warning', 'note')
    assert res['message']['text']
    for loc in res.get('locations', []):
        phys = loc['physicalLocation']
        uri = phys['artifactLocation']['uri']
        assert uri and '\\' not in uri and '/..' not in uri and not uri.startswith('./'), uri
        reg = phys['region']
        assert reg['startLine'] >= 1 and reg['startColumn'] >= 1
        assert reg['endLine'] >= reg['startLine']
        if reg['endLine'] == reg['startLine']:
            assert reg['endColumn'] >= reg['startColumn']
"#;

fn assert_sarif(r: &Ran, assertions: &str) {
    let script = format!("{SARIF_CHECK_PREFIX}{assertions}\n");
    let output = Command::new("python3")
        .args(["-I", "-c", &script, &r.out])
        .output()
        .expect("python3 runs");
    assert!(
        output.status.success(),
        "{r:?}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn shell_completions_are_valid_and_synced_with_cli_registry() {
    let bash = recant(&["completions", "bash"]);
    assert_eq!((bash.code, bash.err.as_str()), (Exit::Ok, ""), "{bash:?}");
    let mut child = Command::new("bash")
        .arg("-n")
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("bash runs");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(bash.out.as_bytes())
        .expect("write bash completion");
    let status = child.wait_with_output().expect("bash -n finishes");
    assert!(
        status.status.success(),
        "bash -n failed:\n{}",
        String::from_utf8_lossy(&status.stderr)
    );

    let zsh = recant(&["completions", "zsh"]);
    assert_eq!((zsh.code, zsh.err.as_str()), (Exit::Ok, ""), "{zsh:?}");
    assert!(zsh.out.starts_with("#compdef recant\n"), "{}", zsh.out);
    assert!(zsh.out.contains("_arguments -C") && zsh.out.contains("_describe -t commands"));

    let fish = recant(&["completions", "fish"]);
    assert_eq!((fish.code, fish.err.as_str()), (Exit::Ok, ""), "{fish:?}");
    assert!(fish.out.contains("complete -c recant"));
    assert!(fish.out.contains("__fish_use_subcommand"));

    for spec in COMMANDS {
        for (shell, text) in [("bash", &bash.out), ("zsh", &zsh.out), ("fish", &fish.out)] {
            assert!(
                text.contains(spec.name),
                "{shell} completion missing subcommand `{}`",
                spec.name
            );
            for raw_flag in spec.flags {
                let flag = raw_flag.trim_end_matches('=');
                let needle = if shell == "fish" {
                    flag.trim_start_matches('-')
                } else {
                    flag
                };
                assert!(
                    text.contains(needle),
                    "{shell} completion missing flag `{flag}` for `{}`",
                    spec.name
                );
            }
        }
    }

    for bad in [
        &["completions"][..],
        &["completions", "powershell"],
        &["completions", "bash", "extra"],
    ] {
        assert_eq!(recant(bad).code, Exit::Usage, "{bad:?}");
    }
}

#[test]
fn man_pages_render_valid_roff_for_all_four_tools_and_out_dir() {
    let default_page = recant(&["man"]);
    assert_eq!(
        (default_page.code, default_page.err.as_str()),
        (Exit::Ok, "")
    );

    let tools = ["recant", "recant-emu", "recant-fmt", "recant-lsp"];
    let mut rendered = Vec::new();
    for tool in tools {
        let r = recant(&["man", tool]);
        assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""), "{tool}: {r:?}");
        for macro_line in [
            &format!(".TH \"{}\" \"1\"", tool.to_ascii_uppercase()),
            ".SH NAME",
            ".SH SYNOPSIS",
            ".SH DESCRIPTION",
            ".SH OPTIONS",
            ".SH EXIT STATUS",
        ] {
            assert!(
                r.out.contains(macro_line),
                "{tool} man page missing `{macro_line}`:\n{}",
                r.out
            );
        }
        rendered.push((tool, r.out));
    }
    assert_eq!(default_page.out, rendered[0].1);
    for spec in COMMANDS {
        assert!(
            rendered[0].1.contains(spec.name),
            "recant.1 missing subcommand `{}`",
            spec.name
        );
    }
    for needle in [
        ".SH DEBUGGER\n.nf\n",
        "return, rreturn: run to the next or previous procedure return step (hit return).",
        "returns [PROC]: list every return step of the trace, or only those in PROC,",
        ".SH REPL\n.nf\n",
        ":horizons [PROC]",
        ":ins [PROC]",
        ":outs [PROC]",
        ":zero\\-burn",
    ] {
        assert!(
            rendered[0].1.contains(needle),
            "recant.1 missing `{needle}`"
        );
    }

    assert!(
        rendered[1]
            .1
            .contains(&format!("(default {})", recant_emu::step::DEFAULT_STEPS)),
        "recant-emu.1 must document recant_emu::step::DEFAULT_STEPS"
    );
    for needle in [
        "\\-\\-commands",
        ".SH DEBUGGER",
        "rburn",
        "rpark",
        "runtil PC|LABEL",
        "stats",
        ".IR FILE.s \" | \" \\-\n.br\n",
        ".RB [ \\-\\-zero\\-burn ]\n.RB [ \\-\\-check \" | \" \\-\\-disasm \" | \" \\-\\-round\\-trip ]\n.RB [ \\-\\-stdin\\-filepath\n.IR PATH ]\n.RB [ \\-\\- ]\n.IR FILE.s",
        ".IR W,W,... ]\n.RB [ \\-\\-zero\\-burn ]\n.RB [ \\-\\-stdin\\-filepath\n.IR PATH ]\n.RB [ \\-\\- ]\n.IR FILE.s \" | \" \\-\n.SH DESCRIPTION",
        ".TP\n.B \\-\\-zero\\-burn\nRefuse any assembled program containing a BURN instruction",
        ".TP\n.BI \\-\\-stdin\\-filepath \" PATH\"\nName standard input (\\-) as PATH in diagnostics",
        ".IR FILE.s \" | \" \\-\n.SH DESCRIPTION",
        "Passing \\- instead of FILE.s reads the assembly from standard input.",
        "When FILE is \\-, read debugger commands from standard input in non\\-interactive script mode.",
        ".TP\n.B \\-\\-\nEnd of options: the next argument is the path of the assembly file, even when it is \\-.",
        ".TP\n.B \\-\nRead the assembly from standard input. Standard input cannot also supply debugger commands",
        ".TP\n.B \\-\\-version\n",
    ] {
        assert!(
            rendered[1].1.contains(needle),
            "recant-emu.1 missing `{needle}`"
        );
    }
    for needle in [
        "\\-\\-diff",
        "\\-\\-stdin\\-filepath",
        "under \\-\\-check or \\-\\-diff",
        ".RB [ \\-\\-json ]\n",
        ".TP\n.B \\-\\-json\n",
        "recant.fmt.v1",
        ".TP\n.B \\-\\-version\n",
    ] {
        assert!(
            rendered[2].1.contains(needle),
            "recant-fmt.1 missing `{needle}`"
        );
    }
    assert!(
        !rendered[2].1.contains("\n.rc"),
        "recant-fmt.1 must not start a roff line with `.rc`"
    );
    for needle in [
        ".B recant\\-lsp\n.RB [ \\-\\-stdio \" | \" \\-\\-version \" | \" \\-\\-help ]\n",
        ".TP\n.B \\-\\-stdio\n",
        ".TP\n.B \\-\\-version\n",
        ".TP\n.BR \\-h \", \" \\-\\-help\n",
        ".SH CAPABILITIES\n",
        "textDocument/diagnostic",
        "workspace/diagnostic",
        "textDocument/onTypeFormatting",
        "textDocument/semanticTokens/full/delta",
        "workspace/didChangeWatchedFiles",
        "textDocument/inlayHint",
        "callHierarchy/incomingCalls",
        "callHierarchy/outgoingCalls",
        ".TP\n.B 0\n",
        ".TP\n.B 1\n",
        ".TP\n.B 2\nCommand\\-line usage error",
    ] {
        assert!(
            rendered[3].1.contains(needle),
            "recant-lsp.1 missing `{needle}`"
        );
    }
    assert!(
        !rendered[3].1.contains("takes no command"),
        "recant-lsp.1 must not claim that the server takes no options"
    );
    for (tool, page) in &rendered {
        for line in page.lines().filter(|line| line.starts_with('.')) {
            let request = line[1..].split(' ').next().unwrap_or_default();
            assert!(
                [
                    "TH", "SH", "B", "I", "BR", "BI", "IR", "RB", "RI", "TP", "PP", "br", "nf",
                    "fi"
                ]
                .contains(&request),
                "{tool}.1 starts a roff line with unintended `.{request}`: {line}"
            );
        }
    }

    let dir = Temp::new("man-out");
    let out_arg = dir.path().to_str().expect("UTF-8");
    let batch = recant(&["man", "--out", out_arg]);
    assert_eq!(
        (batch.code, batch.out.as_str(), batch.err.as_str()),
        (Exit::Ok, "", "")
    );
    for (tool, expected) in &rendered {
        let written = fs::read_to_string(dir.path().join(format!("{tool}.1"))).expect("man file");
        assert_eq!(&written, expected, "{tool}.1 mismatch");
    }
    let _ = fs::remove_dir_all(dir.path());

    let one_dir = Temp::new("man-one");
    let one_arg = one_dir.path().to_str().expect("UTF-8");
    let one = recant(&["man", "recant-lsp", "--out", one_arg]);
    assert_eq!(
        (one.code, one.out.as_str(), one.err.as_str()),
        (Exit::Ok, "", "")
    );
    let written = fs::read_to_string(one_dir.path().join("recant-lsp.1")).expect("lsp man file");
    assert_eq!(written, rendered[3].1);
    for other in ["recant.1", "recant-emu.1", "recant-fmt.1"] {
        assert!(
            !one_dir.path().join(other).exists(),
            "single-tool --out must not write {other}"
        );
    }
    let _ = fs::remove_dir_all(one_dir.path());

    for bad in [
        &["man", "unknown-tool"][..],
        &["man", "--out"],
        &["man", "--out", "a", "--out", "b"],
        &["man", "recant", "recant-emu"],
        &["man", "--nope"],
    ] {
        assert_eq!(recant(bad).code, Exit::Usage, "{bad:?}");
    }
}

#[test]
fn check_sarif_clean_and_failing_diagnostics_and_flag_conflicts() {
    let root = repo_root();
    for rel in [
        "spec/lang/examples/scoped/with_feistel.rc",
        "spec/lang/examples/scoped/secret_arx_mac.rc",
    ] {
        let r = recant_in(&root, &["check", rel, "--format", "sarif"]);
        assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""), "{rel}: {r:?}");
        assert_sarif(&r, "assert results == []");
    }

    let syn_src = example("scoped/with_feistel.rc").replacen("s.l ^= f", "s.l ^=", 1);
    let syn_file = Temp::with("sarif-syn.rc", &syn_src);
    let syn = recant(&[
        "check",
        syn_file.path().to_str().unwrap(),
        "--format",
        "sarif",
    ]);
    assert_eq!(
        (syn.code, syn.err.as_str()),
        (Exit::Diagnostics, ""),
        "{syn:?}"
    );
    assert_sarif(
        &syn,
        "assert any(x['ruleId'].startswith('R-SYN-') for x in results)\n\
         r = next(x for x in results if x['ruleId'].startswith('R-SYN-'))\n\
         assert r['locations'][0]['physicalLocation']['region']['startLine'] == 55\n\
         assert r['locations'][0]['physicalLocation']['region']['startColumn'] == 3",
    );

    let sec_src = example("scoped/secret_arx_mac.rc").replacen(
        "\n  out ^= declassify(s.a ^ s.b)",
        "\n  out ^= s.a ^ s.b",
        1,
    );
    let sec_file = Temp::with("sarif-sec.rc", &sec_src);
    let sec = recant(&[
        "check",
        sec_file.path().to_str().unwrap(),
        "--format",
        "sarif",
    ]);
    assert_eq!(
        (sec.code, sec.err.as_str()),
        (Exit::Diagnostics, ""),
        "{sec:?}"
    );
    assert_sarif(
        &sec,
        "r, = [x for x in results if x['ruleId'] == 'R-SEC-004']\n\
         assert 'L8' in r['properties']['laws']\n\
         assert 'L8' in rules['R-SEC-004']['properties']['tags']\n\
         assert r['locations'][0]['physicalLocation']['region']['startLine'] == 73",
    );

    let chg = recant_in(
        &root,
        &[
            "check",
            "spec/lang/examples/memory/park_stops.rc",
            "--format",
            "sarif",
        ],
    );
    assert_eq!(
        (chg.code, chg.err.as_str()),
        (Exit::Diagnostics, ""),
        "{chg:?}"
    );
    assert_sarif(
        &chg,
        "assert results and all(x['ruleId'].startswith('R-CHG-') for x in results)\n\
         assert results[0]['locations'][0]['physicalLocation']['artifactLocation']['uri'] == 'spec/lang/examples/memory/park_stops.rc'\n\
         assert 'L2' in results[0]['properties']['laws']",
    );

    let nrg_src = example("scoped/with_feistel.rc").replacen(
        "#[budget(data <= 173)]",
        "#[budget(data <= 1)]",
        1,
    );
    let nrg_file = Temp::with("sarif-nrg.rc", &nrg_src);
    let nrg = recant(&[
        "check",
        nrg_file.path().to_str().unwrap(),
        "--format",
        "sarif",
    ]);
    assert_eq!(
        (nrg.code, nrg.err.as_str()),
        (Exit::Diagnostics, ""),
        "{nrg:?}"
    );
    assert_sarif(
        &nrg,
        "assert any(x['ruleId'] == 'R-NRG-003' for x in results)\n\
         r = next(x for x in results if x['ruleId'] == 'R-NRG-003')\n\
         assert 'L5' in r['properties']['laws']",
    );

    let feistel = examples_dir().join("scoped/with_feistel.rc");
    let f = feistel.to_str().unwrap();
    for bad in [
        &["check", f, "--json", "--format", "sarif"][..],
        &["check", f, "--format", "xml"],
        &["test", f, "--json", "--format", "sarif"],
        &["test", f, "--format", "xml"],
    ] {
        assert_eq!(recant(bad).code, Exit::Usage, "{bad:?}");
    }
}

#[test]
fn test_runner_sarif_covers_clean_and_failing_suites() {
    let root = repo_root();
    let clean = recant_in(
        &root,
        &[
            "test",
            "spec/lang/examples/scoped/with_feistel.rc",
            "spec/lang/examples/scoped/secret_arx_mac.rc",
            "--format",
            "sarif",
        ],
    );
    assert_eq!(
        (clean.code, clean.err.as_str()),
        (Exit::Ok, ""),
        "{clean:?}"
    );
    assert_sarif(&clean, "assert results == []");

    let syn_file = Temp::with(
        "test-sarif-syn.rc",
        &example("scoped/with_feistel.rc").replacen("s.l ^= f", "s.l ^=", 1),
    );
    let sec_file = Temp::with(
        "test-sarif-sec.rc",
        &example("scoped/secret_arx_mac.rc").replacen(
            "\n  out ^= declassify(s.a ^ s.b)",
            "\n  out ^= s.a ^ s.b",
            1,
        ),
    );
    let budget_file = Temp::with(
        "test-sarif.budgets",
        "spec/lang/examples/chacha_quarter_round.rc main data<=0\n",
    );
    let mixed = recant_in(
        &root,
        &[
            "test",
            "spec/lang/examples/memory/park_stops.rc",
            "spec/lang/examples/chacha_quarter_round.rc",
            syn_file.path().to_str().unwrap(),
            sec_file.path().to_str().unwrap(),
            "--budgets",
            budget_file.path().to_str().unwrap(),
            "--format",
            "sarif",
        ],
    );
    assert_eq!(mixed.code, Exit::Diagnostics, "{mixed:?}");
    assert_sarif(
        &mixed,
        "ids = [x['ruleId'] for x in results]\n\
         assert any(i.startswith('R-SYN-') for i in ids), ids\n\
         assert any(i.startswith('R-SEC-') for i in ids), ids\n\
         assert any(i.startswith('R-CHG-') for i in ids), ids\n\
         assert 'R-NRG-003' in ids, ids\n\
         nrg = next(x for x in results if x['ruleId'] == 'R-NRG-003')\n\
         assert nrg['locations'][0]['physicalLocation']['artifactLocation']['uri'] == 'spec/lang/examples/chacha_quarter_round.rc'\n\
         assert 'L5' in nrg['properties']['laws']",
    );
}

#[test]
fn sarif_uri_rfc3986_and_test_keeps_budget_errors_after_vector_failures() {
    let encoded = recant_cli::sarif::normalize_uri("dir/file\"q[0]{1}\\back\n.rc");
    assert_eq!(encoded, "dir/file%22q%5B0%5D%7B1%7D%5Cback%0A.rc");

    let dir = Temp::new("sarif-vec-budget");
    fs::create_dir_all(dir.path()).expect("mkdir");
    let lib = dir.path().join("lib.rc");
    fs::write(&lib, "// run: [0] -> [0]\nx\nprocedure inc\n  x += 1\n").expect("write lib");
    let budgets = dir.path().join("lib.budgets");
    let prog_id = recant_cli::energy_budget::locate(lib.to_str().unwrap()).0;
    fs::write(&budgets, format!("{prog_id} main data<=0\n")).expect("write budgets");
    let r = recant(&[
        "test",
        lib.to_str().unwrap(),
        "--budgets",
        budgets.to_str().unwrap(),
        "--format",
        "sarif",
    ]);
    assert_eq!((r.code, r.err.as_str()), (Exit::Diagnostics, ""), "{r:?}");
    assert_sarif(
        &r,
        "msgs = [x['message']['text'] for x in results]\n\
         assert len(msgs) == 2, msgs\n\
         assert any('a run line needs a procedure main' in m for m in msgs), msgs\n\
         assert any('budget names a library' in m for m in msgs), msgs",
    );
    let _ = fs::remove_dir_all(dir.path());
}
