#![doc = "`recant debug --zero-burn` (#1790) on the real binary: a clean program is traced as without the flag, and a program whose R-MIR holds a burn or unburn is refused before the store, the trace and the script are read."]

use crate::support::{Ran, Temp, recant};
use recant_cli::exit::Exit;

const CLEAN: &str = "x\nprocedure main\n x += 2;\n x += 3;\n x += 4\n";

const NAMED: &str = "edition \"2027\"\nx: u32\nfn main() {\n    x += 1;\n    x += 2;\n}\n";

const BURN: &str = "a b\n\nprocedure main\n  if a == 0 then skip else b += a; burn a fi b == 0\n";

const HELPER: &str = r#"edition "2027"
y: u32
fn unused() {
    burn y
}
fn main() {
    y += 1
}
"#;

const SCRIPT: &str = "# walk two steps\nstep\n\nstep\nstatus\nquit\nstep\n";

const WALK: &[&str] = &["--commands", "step; status; back; continue"];

fn path(file: &Temp) -> &str {
    file.path().to_str().unwrap()
}

fn debug(file: &Temp, flags: &[&str], code: Exit) -> Ran {
    let args = [&["debug", path(file)], flags].concat();
    let r = recant(&args);
    assert_eq!(r.code, code, "{args:?}: {r:?}");
    r
}

fn refusal(file: &Temp, burns: usize) -> String {
    format!(
        "recant: error: --zero-burn failed: {} contains {burns} burn/unburn instruction(s)\n",
        path(file)
    )
}

fn same_with_and_without(file: &Temp, flags: &[&str]) {
    let plain = debug(file, flags, Exit::Ok);
    assert!(plain.err.is_empty(), "{flags:?}: {plain:?}");
    assert!(!plain.out.is_empty(), "{flags:?}: {plain:?}");
    for gated in [
        [flags, &["--zero-burn"]].concat(),
        [&["--zero-burn"], flags].concat(),
    ] {
        let r = debug(file, &gated, Exit::Ok);
        assert_eq!(
            (r.out.as_str(), r.err.as_str()),
            (plain.out.as_str(), ""),
            "{gated:?}"
        );
    }
}

#[test]
fn debug_zero_burn_traces_a_clean_program_as_without_the_flag() {
    let clean = Temp::with("debug-zero-burn-clean.rc", CLEAN);
    let named = Temp::with("debug-zero-burn-named.rc", NAMED);
    let script = Temp::with("debug-zero-burn-script.txt", SCRIPT);
    let script = path(&script);
    for flags in [
        WALK,
        &["--json", "--commands", "step 2; print; back"],
        &["--store", "7", "--commands", "step; print"],
        &["--store", "9", "--backward", "--commands", "step; status"],
        &["--backward", "--json", "--commands", "continue"],
        &["--opt", "--commands", "continue; back"],
        &["--opt", "--json", "--commands", "step; status"],
        &["--max-events", "5", "--commands", "continue"],
        &["--script", script],
        &["--json", "--script", script],
        &["--opt", "--backward", "--json", "--script", script],
    ] {
        same_with_and_without(&clean, flags);
    }
    for flags in [
        WALK,
        &["--named", "--commands", "step; status"],
        &["--named", "--json", "--commands", "step; print x"],
        &["--named", "--set", "x=5", "--commands", "continue"],
        &[
            "--named", "--opt", "--json", "--set", "x=5", "--script", script,
        ],
        &["--named", "--backward", "--script", script],
    ] {
        same_with_and_without(&named, flags);
    }
}

#[test]
fn debug_zero_burn_refuses_a_burn_in_main_or_in_an_uncalled_procedure() {
    let burn = Temp::with("debug-zero-burn-main.rc", BURN);
    let helper = Temp::with("debug-zero-burn-helper.rc", HELPER);
    for file in [&burn, &helper] {
        let want = refusal(file, 1);
        for mode in [
            &[][..],
            &["--json"],
            &["--opt"],
            &["--opt", "--json"],
            &["--backward"],
            &["--backward", "--json"],
            &["--max-events", "1", "--json"],
        ] {
            for gated in [
                [&["--zero-burn"], mode, WALK].concat(),
                [mode, WALK, &["--zero-burn"]].concat(),
            ] {
                let r = debug(file, &gated, Exit::Diagnostics);
                assert_eq!(
                    (r.out.as_str(), r.err.as_str()),
                    ("", want.as_str()),
                    "{gated:?}"
                );
            }
        }
    }
    let want = refusal(&helper, 1);
    for mode in [&["--named"][..], &["--named", "--json"]] {
        let r = debug(
            &helper,
            &[mode, WALK, &["--zero-burn"]].concat(),
            Exit::Diagnostics,
        );
        assert_eq!(
            (r.out.as_str(), r.err.as_str()),
            ("", want.as_str()),
            "{mode:?}"
        );
    }
}

#[test]
fn debug_without_zero_burn_traces_a_burning_program() {
    let burn = Temp::with("debug-zero-burn-plain-main.rc", BURN);
    let helper = Temp::with("debug-zero-burn-plain-helper.rc", HELPER);
    for file in [&burn, &helper] {
        for mode in [&[][..], &["--json"], &["--opt"], &["--opt", "--json"]] {
            let r = debug(file, &[mode, WALK].concat(), Exit::Ok);
            assert!(r.err.is_empty(), "{mode:?}: {r:?}");
            assert!(!r.out.is_empty(), "{mode:?}: {r:?}");
        }
    }
    let r = debug(
        &burn,
        &["--store", "3,0", "--commands", "continue; burns"],
        Exit::Ok,
    );
    assert!(!r.out.contains("--zero-burn"), "{r:?}");
}

#[test]
fn debug_zero_burn_refuses_before_the_store_and_the_script_are_read() {
    let burn = Temp::with("debug-zero-burn-order-main.rc", BURN);
    let helper = Temp::with("debug-zero-burn-order-helper.rc", HELPER);
    for (file, bad) in [
        (&burn, &["--store", "1", "--commands", "status"][..]),
        (&helper, &["--store", "1,2,3", "--commands", "status"]),
        (&helper, &["--set", "nope=1", "--commands", "status"]),
        (&burn, &["--set", "nope=1", "--commands", "status"]),
        (&burn, &["--script", "/nonexistent"]),
        (&helper, &["--script", "/nonexistent"]),
        (
            &helper,
            &[
                "--named",
                "--json",
                "--set",
                "nope=1",
                "--script",
                "/nonexistent",
            ],
        ),
    ] {
        let plain = debug_any(file, bad);
        assert_ne!(plain.code, Exit::Ok, "{bad:?}: {plain:?}");
        assert_ne!(plain.code, Exit::Diagnostics, "{bad:?}: {plain:?}");
        assert!(plain.out.is_empty(), "{bad:?}: {plain:?}");
        assert!(!plain.err.contains("--zero-burn"), "{bad:?}: {plain:?}");
        let r = debug(file, &[bad, &["--zero-burn"]].concat(), Exit::Diagnostics);
        assert_eq!(
            (r.out.as_str(), r.err.as_str()),
            ("", refusal(file, 1).as_str()),
            "{bad:?}"
        );
    }
}

fn debug_any(file: &Temp, flags: &[&str]) -> Ran {
    recant(&[&["debug", path(file)], flags].concat())
}

#[test]
fn debug_zero_burn_leaves_a_clean_program_its_own_errors() {
    let clean = Temp::with("debug-zero-burn-clean-order.rc", CLEAN);
    for bad in [
        &["--store", "1,2,3", "--commands", "status"][..],
        &["--set", "nope=1", "--commands", "status"],
        &["--script", "/nonexistent"],
    ] {
        let plain = debug_any(&clean, bad);
        let gated = debug_any(&clean, &[bad, &["--zero-burn"]].concat());
        assert_ne!(plain.code, Exit::Ok, "{bad:?}: {plain:?}");
        assert_eq!(
            (gated.code, gated.out.as_str(), gated.err.as_str()),
            (plain.code, plain.out.as_str(), plain.err.as_str()),
            "{bad:?}"
        );
        assert!(!gated.err.contains("--zero-burn"), "{bad:?}: {gated:?}");
    }
}

#[test]
fn debug_zero_burn_usage_errors() {
    let clean = Temp::with("debug-zero-burn-usage-clean.rc", CLEAN);
    let burn = Temp::with("debug-zero-burn-usage-burn.rc", BURN);
    for file in [&clean, &burn] {
        for flags in [
            &["--zero-burn", "--zero-burn"][..],
            &[
                "--zero-burn",
                "--json",
                "--commands",
                "status",
                "--zero-burn",
            ],
        ] {
            let r = debug(file, flags, Exit::Usage);
            assert!(r.out.is_empty(), "{flags:?}: {r:?}");
            assert!(
                r.err.contains("--zero-burn is given twice"),
                "{flags:?}: {r:?}"
            );
        }
        let valued = debug(file, &["--zero-burn=yes"], Exit::Usage);
        assert!(valued.out.is_empty(), "{valued:?}");
        assert!(
            valued.err.contains("debug takes no flag `--zero-burn=yes`"),
            "{valued:?}"
        );
    }
    let after = debug(
        &clean,
        &["--commands", "status", "--", "--zero-burn"],
        Exit::Usage,
    );
    assert!(
        after.err.contains("a second file `--zero-burn`"),
        "{after:?}"
    );
}

fn section<'a>(all: &'a str, open: &str, close: &str) -> &'a str {
    let at = all.find(open).expect(open);
    let len = all[at..].find(close).expect(close);
    &all[at..at + len]
}

#[test]
fn debug_zero_burn_is_in_help_man_and_completions() {
    let help = recant(&["--help"]);
    assert_eq!(help.code, Exit::Ok, "{help:?}");
    let usage = section(&help.out, "  recant debug FILE.rc", "  recant profile");
    assert!(
        usage.contains("[--script FILE | --commands CMDS] [--json] [--named] [--zero-burn]\n"),
        "{usage}"
    );

    let man = recant(&["man", "recant"]);
    assert_eq!(man.code, Exit::Ok, "{man:?}");
    assert!(man.out.contains(".B \\-\\-zero\\-burn"), "{man:?}");
    assert!(man.out.contains("is traced (debug)"), "{man:?}");

    let bash = recant(&["completions", "bash"]);
    assert_eq!(bash.code, Exit::Ok, "{bash:?}");
    let part = section(&bash.out, "\n    debug)\n", "\n    fmt)\n");
    assert!(part.contains("--opt --zero-burn --max-events"), "{part}");

    let zsh = recant(&["completions", "zsh"]);
    assert_eq!(zsh.code, Exit::Ok, "{zsh:?}");
    let part = section(&zsh.out, "\n        debug)\n", "\n        fmt)\n");
    assert!(part.contains("'--zero-burn["), "{part}");
    assert!(part.contains("is traced (debug)"), "{part}");

    let fish = recant(&["completions", "fish"]);
    assert_eq!(fish.code, Exit::Ok, "{fish:?}");
    assert!(
        fish.out
            .contains("-n '__fish_seen_subcommand_from debug' -l zero-burn -d "),
        "{fish:?}"
    );
}
