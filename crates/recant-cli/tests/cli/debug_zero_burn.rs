#![doc = "`recant debug --zero-burn` (#1790) on the real binary: clean tracing, burn refusal in main or uncalled procedures before reading store/script, and usage errors."]

use crate::support::{Ran, Temp, recant};
use recant_cli::exit::Exit;

const CLEAN: &str = "x\nprocedure main\n x += 2;\n x += 3;\n x += 4\n";
const NAMED: &str = "edition \"2027\"\nx: u32\nfn main() {\n    x += 1;\n    x += 2;\n}\n";
const BURN: &str = "a b\n\nprocedure main\n  if a == 0 then skip else b += a; burn a fi b == 0\n";
const HELPER: &str =
    "edition \"2027\"\ny: u32\nfn unused() {\n    burn y\n}\nfn main() {\n    y += 1\n}\n";
const SCRIPT: &str = "# walk two steps\nstep\n\nstep\nstatus\nquit\nstep\n";
const WALK: &[&str] = &["--commands", "step; status; back; continue"];

fn path(file: &Temp) -> &str {
    file.path().to_str().unwrap()
}

fn debug(file: &Temp, flags: &[&str], code: Exit) -> Ran {
    let mut args = vec!["debug", path(file)];
    args.extend_from_slice(flags);
    let r = recant(&args);
    assert_eq!(r.code, code, "{args:?}: {r:?}");
    r
}

fn debug_any(file: &Temp, flags: &[&str]) -> Ran {
    let mut args = vec!["debug", path(file)];
    args.extend_from_slice(flags);
    recant(&args)
}

fn refusal(file: &Temp, burns: usize) -> String {
    format!(
        "recant: error: --zero-burn failed: {} contains {burns} burn/unburn instruction(s)\n",
        path(file)
    )
}

fn same_with_and_without(file: &Temp, flags: &[&str], both_orders: bool) {
    let plain = debug(file, flags, Exit::Ok);
    assert!(plain.err.is_empty(), "{flags:?}: {plain:?}");
    assert!(!plain.out.is_empty(), "{flags:?}: {plain:?}");
    let check = |gated: &[&str]| {
        let r = debug(file, gated, Exit::Ok);
        assert_eq!(
            (r.out.as_str(), r.err.as_str()),
            (plain.out.as_str(), ""),
            "{gated:?}"
        );
    };
    check(&[flags, &["--zero-burn"]].concat());
    if both_orders {
        check(&[&["--zero-burn"], flags].concat());
    }
}

#[test]
fn debug_zero_burn_traces_a_clean_program_as_without_the_flag() {
    let clean = Temp::with("debug-zero-burn-clean.rc", CLEAN);
    let named = Temp::with("debug-zero-burn-named.rc", NAMED);
    let burn = Temp::with("debug-zero-burn-plain.rc", BURN);
    let script = Temp::with("debug-zero-burn-script.txt", SCRIPT);
    let sp = path(&script);
    same_with_and_without(&clean, WALK, true);
    for flags in [
        &["--json", "--commands", "step 2; print; back"][..],
        &["--store", "9", "--backward", "--commands", "step; status"],
        &["--opt", "--json", "--commands", "step; status"],
        &["--max-events", "5", "--commands", "continue"],
        &["--opt", "--backward", "--json", "--script", sp],
    ] {
        same_with_and_without(&clean, flags, false);
    }
    let opt_script = ["--named", "--opt", "--json", "--set", "x=5", "--script", sp];
    same_with_and_without(&named, &opt_script, true);
    for flags in [
        WALK,
        &["--named", "--json", "--commands", "step; print x"],
        &["--named", "--backward", "--script", sp],
    ] {
        same_with_and_without(&named, flags, false);
    }
    let plain = debug(
        &burn,
        &["--store", "3,0", "--commands", "continue; burns"],
        Exit::Ok,
    );
    assert!(plain.err.is_empty() && !plain.out.contains("--zero-burn"));
    for bad in [
        &["--store", "1,2,3", "--commands", "status"][..],
        &["--set", "nope=1", "--commands", "status"],
        &["--script", "/nonexistent"],
    ] {
        let a = debug_any(&clean, bad);
        let b = debug_any(&clean, &[bad, &["--zero-burn"]].concat());
        assert_ne!(a.code, Exit::Ok, "{bad:?}: {a:?}");
        assert_eq!((b.code, b.out, b.err), (a.code, a.out, a.err), "{bad:?}");
    }
}

#[test]
fn debug_zero_burn_refuses_burn_in_main_or_uncalled_proc() {
    let burn = Temp::with("debug-zero-burn-main.rc", BURN);
    let helper = Temp::with("debug-zero-burn-helper.rc", HELPER);
    for file in [&burn, &helper] {
        let want = refusal(file, 1);
        let check = |gated: &[&str]| {
            let r = debug(file, gated, Exit::Diagnostics);
            assert_eq!(
                (r.out.as_str(), r.err.as_str()),
                ("", want.as_str()),
                "{gated:?}"
            );
        };
        check(&[WALK, &["--zero-burn"]].concat());
        for mode in [
            &[][..],
            &["--json"],
            &["--opt", "--json"],
            &["--backward", "--json"],
        ] {
            check(&[&["--zero-burn"], mode, WALK].concat());
        }
    }
    let want_h = refusal(&helper, 1);
    let r = debug(
        &helper,
        &["--named", "--json", "--commands", "status", "--zero-burn"],
        Exit::Diagnostics,
    );
    assert_eq!((r.out.as_str(), r.err.as_str()), ("", want_h.as_str()));
    for (file, bad) in [
        (&burn, &["--store", "1", "--commands", "status"][..]),
        (&helper, &["--set", "nope=1", "--commands", "status"]),
        (&burn, &["--script", "/nonexistent"]),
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
        assert!(plain.out.is_empty() && !plain.err.contains("--zero-burn"));
        let r = debug(file, &[bad, &["--zero-burn"]].concat(), Exit::Diagnostics);
        assert_eq!(
            (r.out.as_str(), r.err.as_str()),
            ("", refusal(file, 1).as_str()),
            "{bad:?}"
        );
    }
}

#[test]
fn debug_zero_burn_usage_errors() {
    let clean = Temp::with("debug-zero-burn-usage-clean.rc", CLEAN);
    let burn = Temp::with("debug-zero-burn-usage-burn.rc", BURN);
    for file in [&clean, &burn] {
        let twice = debug(file, &["--zero-burn", "--zero-burn"], Exit::Usage);
        assert!(twice.out.is_empty());
        let msg = "--zero-burn is given twice";
        assert!(twice.err.contains(msg), "{twice:?}");
        let valued = debug(file, &["--zero-burn=yes"], Exit::Usage);
        assert!(valued.out.is_empty());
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
