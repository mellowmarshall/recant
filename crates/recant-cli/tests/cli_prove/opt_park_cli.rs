//! Tier 1 CLI integration tests for `--opt-park` (#2229, Part of #2001):
//! offline fail-closed behavior without Z3, silent no-op on programs with no
//! break-even idle spans, `#[budget(parks <= 0)]` and external `--budgets`
//! enforcement, additive JSON markers (including quad composition on `build`
//! and `run`), `run --trace` `SourceMap` dropping, `--lift` and `NEEDS_OPT`
//! refusals, `--help` `UNCALIBRATED [I]` disclosure, and shell completions.

use crate::support::{Ran, Temp, examples_dir, no_tools, recant, recant_tools};
use recant_cli::exit::Exit;
use recant_cli::opt_park::NOT_LIFTED;
use recant_cli::opt_pebble::NEEDS_OPT;
use std::path::{Path, PathBuf};

const NO_PARK: &str = "recant: warning: --opt-park: no park: ";
const NESTED_START: &str = "3,4,0,0,0,0";
const Q16_START: &str = "98304,163840,0,0,0,0,0,0,0,0,0";
const BFLY_START: &str = "1000,4294966296,500,250,32767,0,0,0,0,0,0,0,0,0,0";
const DOT_START: &str = "1,2,3,4,5,6,0,0";

const BUDGETED_PARK: &str = "\
x y acc z

procedure sq
  local t = x * x do
    local u = y * y do
      acc += t + u
    delocal u = y * y
  delocal t = x * x

#[budget(parks <= 0)]
procedure main
  call sq;
  z ^= acc;
  uncall sq
";

fn scoped(name: &str) -> String {
    examples_dir()
        .join("scoped")
        .join(name)
        .display()
        .to_string()
}

fn dot_fixture() -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/pebble_dot_product.rc")
        .display()
        .to_string()
}

fn path(p: &Path) -> &str {
    p.to_str().expect("UTF-8 path")
}

fn offline(args: &[&str]) -> Ran {
    recant_tools(args, &no_tools())
}

#[test]
fn opt_park_fails_closed_without_z3_and_is_silent_when_no_span_breaks_even() {
    let nested = scoped("nested_locals.rc");
    let q16 = scoped("q16_sat.rc");
    let bfly = scoped("fft_bfly_q15.rc");
    let fft8 = scoped("fft8_q15.rc");

    for file in [&nested, &q16, &bfly, &fft8] {
        let with = offline(&["build", file, "--opt-park"]);
        let plain = offline(&["build", file]);
        assert_eq!((with.code, &with.out), (Exit::Ok, &plain.out), "{file}");
        assert_eq!(with.err.matches(NO_PARK).count(), 1, "{file}: {}", with.err);
        assert!(
            with.err
                .contains("parking needs its certificate, and there is no Z3"),
            "{file}: {}",
            with.err
        );
    }

    let mir_with = offline(&["mir", &nested, "--opt-park"]);
    let mir_plain = offline(&["mir", &nested]);
    assert_eq!(
        (mir_with.code, &mir_with.out),
        (Exit::Ok, &mir_plain.out),
        "{mir_with:?}"
    );
    assert!(mir_with.err.contains(NO_PARK), "{}", mir_with.err);

    let c_with = offline(&["build", &nested, "--emit", "c", "--opt-park"]);
    let c_plain = offline(&["build", &nested, "--emit", "c"]);
    assert_eq!(
        (c_with.code, &c_with.out),
        (Exit::Ok, &c_plain.out),
        "{c_with:?}"
    );
    assert!(c_with.err.contains(NO_PARK), "{}", c_with.err);

    let prof_core = offline(&[
        "profile",
        "--core",
        &nested,
        "--store",
        NESTED_START,
        "--opt-park",
    ]);
    assert_eq!(prof_core.code, Exit::Ok, "{prof_core:?}");
    assert!(prof_core.err.contains(NO_PARK), "{}", prof_core.err);

    let prof_energy = offline(&[
        "profile",
        "--energy",
        "--json",
        &bfly,
        "--store",
        BFLY_START,
        "--opt-park",
    ]);
    let prof_plain = offline(&[
        "profile", "--energy", "--json", &bfly, "--store", BFLY_START,
    ]);
    assert_eq!(
        (prof_energy.code, &prof_energy.out),
        (Exit::Ok, &prof_plain.out),
        "{prof_energy:?}"
    );
    assert!(prof_energy.err.contains(NO_PARK), "{}", prof_energy.err);

    for noop in ["popcount.rc", "bitonic8.rc"] {
        let f = scoped(noop);
        let with = offline(&["build", &f, "--opt-park"]);
        let plain = offline(&["build", &f]);
        assert_eq!(
            (with.code, &with.out, with.err.as_str()),
            (Exit::Ok, &plain.out, ""),
            "{noop}: {with:?}"
        );
    }
}

#[test]
fn opt_park_emits_additive_json_drops_trace_lines_and_composes_flags() {
    let nested = scoped("nested_locals.rc");
    let q16 = scoped("q16_sat.rc");
    let dot = dot_fixture();

    let build_json = offline(&["build", &nested, "--opt-park", "--json"]);
    assert_eq!(build_json.code, Exit::Ok, "{build_json:?}");
    assert!(
        build_json.out.contains("\"opt\":false,")
            && build_json.out.contains(",\"opt_park\":true,\"asm\":"),
        "{}",
        build_json.out
    );
    assert!(!build_json.out.contains("opt_pebble"), "{}", build_json.out);
    assert!(!build_json.out.contains("opt_sched"), "{}", build_json.out);

    let build_plain = offline(&["build", &nested, "--json"]);
    assert!(!build_plain.out.contains("opt_park"), "{}", build_plain.out);

    let run_json = offline(&[
        "run",
        &nested,
        "--store",
        NESTED_START,
        "--opt-park",
        "--json",
    ]);
    assert_eq!(run_json.code, Exit::Ok, "{run_json:?}");
    assert!(
        run_json.out.ends_with(",\"opt_park\":true}\n"),
        "{}",
        run_json.out
    );

    let both_json = offline(&[
        "run",
        &q16,
        "--store",
        Q16_START,
        "--engine",
        "both",
        "--opt-park",
        "--json",
    ]);
    assert_eq!(both_json.code, Exit::Ok, "{both_json:?}");
    assert!(
        both_json
            .out
            .contains("\"opt\":false,\"opt_park\":true,\"start\":"),
        "{}",
        both_json.out
    );

    let trace_json = offline(&[
        "run",
        &nested,
        "--store",
        NESTED_START,
        "--trace",
        "--json",
        "--opt-park",
    ]);
    assert_eq!(trace_json.code, Exit::Ok, "{trace_json:?}");
    assert!(
        trace_json.out.contains("\"line\":null"),
        "{}",
        trace_json.out
    );
    assert!(
        trace_json.out.ends_with(",\"opt_park\":true}\n"),
        "{}",
        trace_json.out
    );

    let quad_build = offline(&[
        "build",
        &dot,
        "--opt",
        "--opt-pebble",
        "--opt-park",
        "--opt-sched",
        "--json",
    ]);
    assert_eq!(quad_build.code, Exit::Ok, "{quad_build:?}");
    assert!(
        quad_build.out.contains("\"opt\":true,")
            && quad_build
                .out
                .contains(",\"opt_pebble\":true,\"opt_park\":true,\"opt_sched\":true,\"asm\":"),
        "{}",
        quad_build.out
    );

    let quad_run = offline(&[
        "run",
        &dot,
        "--store",
        DOT_START,
        "--opt",
        "--opt-pebble",
        "--opt-park",
        "--opt-sched",
        "--json",
    ]);
    assert_eq!(quad_run.code, Exit::Ok, "{quad_run:?}");
    assert!(
        quad_run
            .out
            .ends_with(",\"opt_pebble\":true,\"opt_park\":true,\"opt_sched\":true}\n"),
        "{}",
        quad_run.out
    );

    let quad_both = offline(&[
        "run",
        &dot,
        "--store",
        DOT_START,
        "--engine",
        "both",
        "--opt",
        "--opt-pebble",
        "--opt-park",
        "--opt-sched",
        "--json",
    ]);
    assert_eq!(quad_both.code, Exit::Ok, "{quad_both:?}");
    assert!(
        quad_both.out.contains(
            "\"opt\":true,\"opt_pebble\":true,\"opt_park\":true,\"opt_sched\":true,\"start\":"
        ),
        "{}",
        quad_both.out
    );
}

#[test]
fn opt_park_enforces_budgets_refusals_help_and_completions() {
    let budgeted = Temp::with("opt-park-budget.rc", BUDGETED_PARK);
    let bp = path(budgeted.path());
    for args in [
        &["build", bp, "--opt-park"][..],
        &["mir", bp, "--opt-park"][..],
        &["run", bp, "--store", NESTED_START, "--opt-park"][..],
        &["profile", bp, "--store", NESTED_START, "--opt-park"][..],
    ] {
        let r = offline(args);
        assert_eq!(r.code, Exit::Ok, "{args:?}: {r:?}");
        assert!(
            r.err.contains(NO_PARK)
                && r.err.contains("it breaks a declared budget:")
                && r.err.contains("parks<=0"),
            "{args:?}: {}",
            r.err
        );
    }

    let nested = scoped("nested_locals.rc");
    let ext = Temp::with(
        "opt-park.budgets",
        "spec/lang/examples/scoped/nested_locals.rc main parks<=0\n",
    );
    let ext_build = offline(&[
        "build",
        &nested,
        "--budgets",
        path(ext.path()),
        "--opt-park",
    ]);
    let plain_build = offline(&["build", &nested]);
    assert_eq!(
        (ext_build.code, &ext_build.out),
        (Exit::Ok, &plain_build.out),
        "{ext_build:?}"
    );
    assert!(
        ext_build.err.contains(NO_PARK)
            && ext_build.err.contains("it breaks a declared budget:")
            && ext_build.err.contains("parks<=0"),
        "{}",
        ext_build.err
    );

    for extra in [&["--opt-park"][..], &["--opt", "--opt-park"][..]] {
        let mut args = vec!["profile", "k.ll", "--lift", "f"];
        args.extend_from_slice(extra);
        let lifted = recant(&args);
        assert_eq!(lifted.code, Exit::Usage, "{args:?}: {lifted:?}");
        assert!(lifted.err.contains(NOT_LIFTED), "{args:?}: {}", lifted.err);
    }

    for cmd in ["mir", "build", "run", "profile"] {
        let bad = recant(&[cmd, &nested, "--opt-pebble", "--opt-park"]);
        assert_eq!(bad.code, Exit::Usage, "{cmd}: {bad:?}");
        assert!(bad.err.contains(NEEDS_OPT), "{cmd}: {}", bad.err);
    }

    let help = recant(&["--help"]);
    assert_eq!(help.code, Exit::Ok, "{help:?}");
    let flat = help.out.split_whitespace().collect::<Vec<_>>().join(" ");
    for want in [
        "--opt-park",
        "ParkPrice::default()",
        "UNCALIBRATED [I]",
        "#19",
        "SNull",
    ] {
        assert!(flat.contains(want), "help missing {want}");
    }
    for shell in ["bash", "zsh", "fish"] {
        let comp = recant(&["completions", shell]);
        assert_eq!(comp.code, Exit::Ok, "{shell}: {comp:?}");
        assert!(comp.out.contains("--opt-park"), "{shell}: {}", comp.out);
    }
}
