//! End-to-end verification of `recant completions`, `recant man`, and
//! `--format sarif` on `recant check` and `recant test` using the real binary.

use crate::cli_json::{Json, parse};
use crate::support::{Ran, Temp, example, examples_dir, recant, recant_in};
use recant_cli::args_flags::COMMANDS;
use recant_cli::exit::Exit;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

struct SarifDoc {
    rules: BTreeMap<String, Json>,
    results: Vec<Json>,
}

fn parse_sarif(r: &Ran) -> SarifDoc {
    let doc = parse(&r.out);
    assert_eq!(
        doc.field("$schema").as_str(),
        "https://json.schemastore.org/sarif-2.1.0.json",
        "{r:?}"
    );
    assert_eq!(doc.field("version").as_str(), "2.1.0", "{r:?}");
    let runs = doc.field("runs").as_arr();
    assert_eq!(runs.len(), 1, "{r:?}");
    let run = &runs[0];
    let driver = run.field("tool").field("driver");
    assert_eq!(driver.field("name").as_str(), "recant", "{r:?}");
    let mut rules = BTreeMap::new();
    let mut all_tags = BTreeSet::new();
    for rule in driver.field("rules").as_arr() {
        let id = rule.field("id").as_str().to_owned();
        assert!(
            !rule.field("help").field("text").as_str().is_empty(),
            "{id}"
        );
        for tag in rule.field("properties").field("tags").as_arr() {
            all_tags.insert(tag.as_str().to_owned());
        }
        rules.insert(id, rule.clone());
    }
    for prefix in ["R-LEX-", "R-SYN-", "R-WF-", "R-CHG-", "R-SEC-", "R-NRG-"] {
        assert!(rules.keys().any(|k| k.starts_with(prefix)), "{prefix}");
    }
    for n in [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 12] {
        assert!(all_tags.contains(&format!("L{n}")), "missing L{n}");
    }
    let results = run.field("results").as_arr().to_vec();
    for res in &results {
        let rule_id = res.field("ruleId").as_str();
        assert!(rules.contains_key(rule_id), "{rule_id}");
        let level = res.field("level").as_str();
        assert!(matches!(level, "error" | "warning" | "note"), "{level}");
        assert!(!res.field("message").field("text").as_str().is_empty());
        if let Some(locs) = res.get("locations") {
            for loc in locs.as_arr() {
                let phys = loc.field("physicalLocation");
                let uri = phys.field("artifactLocation").field("uri").as_str();
                assert!(
                    !uri.is_empty()
                        && !uri.contains('\\')
                        && !uri.contains("/..")
                        && !uri.starts_with("./"),
                    "{uri}"
                );
                let reg = phys.field("region");
                let sl = reg.field("startLine").as_i64();
                let sc = reg.field("startColumn").as_i64();
                let el = reg.field("endLine").as_i64();
                let ec = reg.field("endColumn").as_i64();
                assert!(sl >= 1 && sc >= 1 && el >= sl, "{reg:?}");
                if el == sl {
                    assert!(ec >= sc, "{reg:?}");
                }
            }
        }
    }
    SarifDoc { rules, results }
}

fn has_str(arr: &Json, want: &str) -> bool {
    arr.as_arr().iter().any(|x| x.as_str() == want)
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
        assert!(parse_sarif(&r).results.is_empty());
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
    let sd = parse_sarif(&syn);
    let r = sd
        .results
        .iter()
        .find(|x| x.field("ruleId").as_str().starts_with("R-SYN-"))
        .expect("R-SYN-");
    let reg = r.field("locations").as_arr()[0]
        .field("physicalLocation")
        .field("region");
    assert_eq!(
        (
            reg.field("startLine").as_i64(),
            reg.field("startColumn").as_i64()
        ),
        (55, 3)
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
    let sd = parse_sarif(&sec);
    let sec_hits: Vec<&Json> = sd
        .results
        .iter()
        .filter(|x| x.field("ruleId").as_str() == "R-SEC-004")
        .collect();
    assert_eq!(sec_hits.len(), 1);
    assert!(has_str(sec_hits[0].field("properties").field("laws"), "L8"));
    assert!(has_str(
        sd.rules["R-SEC-004"].field("properties").field("tags"),
        "L8"
    ));
    assert_eq!(
        sec_hits[0].field("locations").as_arr()[0]
            .field("physicalLocation")
            .field("region")
            .field("startLine")
            .as_i64(),
        73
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
    let sd = parse_sarif(&chg);
    assert!(!sd.results.is_empty());
    assert!(
        sd.results
            .iter()
            .all(|x| x.field("ruleId").as_str().starts_with("R-CHG-"))
    );
    assert_eq!(
        sd.results[0].field("locations").as_arr()[0]
            .field("physicalLocation")
            .field("artifactLocation")
            .field("uri")
            .as_str(),
        "spec/lang/examples/memory/park_stops.rc"
    );
    assert!(has_str(
        sd.results[0].field("properties").field("laws"),
        "L2"
    ));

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
    let sd = parse_sarif(&nrg);
    let r = sd
        .results
        .iter()
        .find(|x| x.field("ruleId").as_str() == "R-NRG-003")
        .expect("R-NRG-003");
    assert!(has_str(r.field("properties").field("laws"), "L5"));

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
    assert!(parse_sarif(&clean).results.is_empty());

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
    let sd = parse_sarif(&mixed);
    let ids: Vec<&str> = sd
        .results
        .iter()
        .map(|x| x.field("ruleId").as_str())
        .collect();
    for prefix in ["R-SYN-", "R-SEC-", "R-CHG-"] {
        assert!(ids.iter().any(|i| i.starts_with(prefix)), "{ids:?}");
    }
    let nrg = sd
        .results
        .iter()
        .find(|x| x.field("ruleId").as_str() == "R-NRG-003")
        .expect("R-NRG-003");
    assert_eq!(
        nrg.field("locations").as_arr()[0]
            .field("physicalLocation")
            .field("artifactLocation")
            .field("uri")
            .as_str(),
        "spec/lang/examples/chacha_quarter_round.rc"
    );
    assert!(has_str(nrg.field("properties").field("laws"), "L5"));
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
    let sd = parse_sarif(&r);
    let msgs: Vec<&str> = sd
        .results
        .iter()
        .map(|x| x.field("message").field("text").as_str())
        .collect();
    assert_eq!(msgs.len(), 2, "{msgs:?}");
    assert!(
        msgs.iter()
            .any(|m| m.contains("a run line needs a procedure main"))
    );
    assert!(msgs.iter().any(|m| m.contains("budget names a library")));
    let _ = fs::remove_dir_all(dir.path());
}
