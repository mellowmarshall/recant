//! Live-Z3 CLI verification for `--opt-park` (#2229, Part of #2001), invoked
//! from Tier 3 `opt_park_z3::with_the_solver_parked_programs_prove_cold_both_ways_and_mutants_are_refuted`.

use crate::support::{Ran, Temp, examples_dir, recant};
use recant_cli::exit::Exit;
use std::path::{Path, PathBuf};

const NO_PARK: &str = "recant: warning: --opt-park: no park: ";
const NESTED_ALT_START: &str = "3,4,7,1,0,0";
const NESTED_ALT_END: &str = "3,4,7,33,0,0";
const Q16_START: &str = "98304,163840,0,0,0,0,0,0,0,0,0";
const Q16_END: &str = "98304,163840,262144,0,4294901760,0,245760,0,0,0,0";
const Q16_BROKEN: &str = "98304,163840,0,0,0,0,0,0,1,0,0";
const BFLY_START: &str = "1000,4294966296,500,250,32767,0,0,0,0,0,0,0,0,0,0";
const FFT8_START: &str = "32767,4294934528,4294934528,4294934528,4294934528,32767,4294934528,32767,32767,32767,32767,32767,32767,32767,32767,32767,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0";
const DOT_START: &str = "1,2,3,4,5,6,0,0";
const DOT_BROKEN: &str = "1,2,3,4,5,6,9,0";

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

const PEBBLE_AND_PARK: &str = "\
x0 x1 x2 x3 x4 x5 acc out aux

procedure work
  acc += x0 * x3;
  acc += x1 * x4;
  acc += x2 * x5;
  acc += x0 ^ x4;
  acc += x1 ^ x5;
  acc += x2 ^ x3;
  acc += x0 + x1;
  acc += x2 + x3;
  acc += x4 + x5

procedure main
  requires acc == 0
  requires out == 0
  call work;
  out ^= acc;
  uncall work;
  aux ^= 1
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

fn family_park_count(json: &str) -> u64 {
    let (_, rest) = json
        .split_once("\"park\":")
        .unwrap_or_else(|| panic!("missing park count in {json}"));
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().expect("numeric park count")
}

fn assert_ok_clean(r: &Ran, label: &str) {
    assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""), "{label}: {r:?}");
}

fn verify_peak_only_kernels() {
    let nested = scoped("nested_locals.rc");
    let mir = recant(&["mir", &nested, "--opt-park"]);
    assert_ok_clean(&mir, "nested mir");
    assert!(
        mir.out.contains("park ") && mir.out.contains("wake "),
        "{}",
        mir.out
    );
    assert!(!mir.out.contains("parkz "), "{}", mir.out);

    let bld = recant(&["build", &nested, "--opt-park", "--json", "--zero-burn"]);
    assert_ok_clean(&bld, "nested build");
    assert!(family_park_count(&bld.out) > 0, "{}", bld.out);
    assert!(bld.out.contains("\"opt_park\":true,"), "{}", bld.out);
    assert!(bld.out.contains("\"zero_burn\":true,"), "{}", bld.out);

    let trip = recant(&[
        "run",
        &nested,
        "--store",
        NESTED_ALT_START,
        "--round-trip",
        "--engine",
        "both",
        "--json",
        "--opt-park",
    ]);
    assert_ok_clean(&trip, "nested round-trip");
    assert!(trip.out.contains("\"passed\":true"), "{}", trip.out);
    assert!(trip.out.contains("\"opt_park\":true,"), "{}", trip.out);

    let back = recant(&[
        "run",
        &nested,
        "--store",
        NESTED_ALT_END,
        "--backward",
        "--engine",
        "both",
        "--opt-park",
    ]);
    assert_ok_clean(&back, "nested backward");
    assert!(back.out.contains("[3, 4, 7, 1, 0, 0]"), "{}", back.out);

    let bad_sassert = recant(&["run", &nested, "--store", "3,4,0,0,0,5", "--opt-park"]);
    assert_eq!(
        (bad_sassert.code, bad_sassert.out.as_str()),
        (Exit::Stop, "stop SAssert\n"),
        "peak-only park must not trigger admits: {bad_sassert:?}"
    );

    let bfly = scoped("fft_bfly_q15.rc");
    let bfly_bld = recant(&["build", &bfly, "--opt-park", "--json", "--zero-burn"]);
    assert_ok_clean(&bfly_bld, "bfly build");
    assert!(family_park_count(&bfly_bld.out) > 0, "{}", bfly_bld.out);
    let bfly_trip = recant(&[
        "run",
        &bfly,
        "--store",
        BFLY_START,
        "--round-trip",
        "--engine",
        "both",
        "--json",
        "--opt-park",
    ]);
    assert_ok_clean(&bfly_trip, "bfly round-trip");
    assert!(
        bfly_trip.out.contains("\"passed\":true"),
        "{}",
        bfly_trip.out
    );

    let fft8 = scoped("fft8_q15.rc");
    let fft_bld = recant(&["build", &fft8, "--opt-park", "--json", "--zero-burn"]);
    assert_ok_clean(&fft_bld, "fft8 build");
    assert!(family_park_count(&fft_bld.out) > 0, "{}", fft_bld.out);
    let fft_trip = recant(&[
        "run",
        &fft8,
        "--store",
        FFT8_START,
        "--round-trip",
        "--engine",
        "both",
        "--opt-park",
    ]);
    assert_ok_clean(&fft_trip, "fft8 round-trip");
    assert!(fft_trip.out.contains("engines: match"), "{}", fft_trip.out);
}

fn verify_nullzero_q16_sat_and_admits() {
    let q16 = scoped("q16_sat.rc");
    let mir = recant(&["mir", &q16, "--opt-park"]);
    assert_ok_clean(&mir, "q16 mir");
    assert!(
        mir.out.contains("park ") && mir.out.contains("parkz ") && mir.out.contains("wakez "),
        "{}",
        mir.out
    );

    let bld = recant(&["build", &q16, "--opt-park", "--json", "--zero-burn"]);
    assert_ok_clean(&bld, "q16 build");
    assert!(family_park_count(&bld.out) > 0, "{}", bld.out);
    assert!(
        bld.out.contains("PARKZ ") && bld.out.contains("WAKEZ "),
        "{}",
        bld.out
    );

    let c = recant(&["build", &q16, "--emit", "c", "--opt-park"]);
    assert_ok_clean(&c, "q16 cgen");
    assert!(c.out.contains("RC_SNULL"), "{}", c.out);

    let trip = recant(&[
        "run",
        &q16,
        "--store",
        Q16_START,
        "--round-trip",
        "--engine",
        "both",
        "--json",
        "--opt-park",
    ]);
    assert_ok_clean(&trip, "q16 round-trip");
    assert!(trip.out.contains("\"passed\":true"), "{}", trip.out);
    assert!(trip.out.contains("\"opt_park\":true,"), "{}", trip.out);

    let trace = recant(&[
        "run",
        &q16,
        "--store",
        Q16_START,
        "--trace",
        "--json",
        "--opt-park",
    ]);
    assert_ok_clean(&trace, "q16 trace");
    assert!(trace.out.contains("\"line\":null"), "{}", trace.out);

    let core = recant(&[
        "profile",
        "--core",
        &q16,
        "--store",
        Q16_START,
        "--opt-park",
    ]);
    assert_ok_clean(&core, "q16 profile core");
    assert!(core.out.contains("PISA-T outcome:"), "{}", core.out);

    let energy = recant(&[
        "profile",
        "--energy",
        "--json",
        &q16,
        "--store",
        Q16_START,
        "--opt-park",
    ]);
    assert_ok_clean(&energy, "q16 profile energy");
    assert!(family_park_count(&energy.out) > 0, "{}", energy.out);

    let why = "--opt-park: the start store breaks main's entry contract, which the NullZero parks assume (";
    for args in [
        &["run", &q16, "--store", Q16_BROKEN, "--opt-park"][..],
        &[
            "run",
            &q16,
            "--store",
            Q16_BROKEN,
            "--engine",
            "both",
            "--opt-park",
        ][..],
        &[
            "run",
            &q16,
            "--store",
            Q16_BROKEN,
            "--round-trip",
            "--opt-park",
        ][..],
        &["profile", &q16, "--store", Q16_BROKEN, "--opt-park"][..],
        &[
            "profile",
            "--core",
            &q16,
            "--store",
            Q16_BROKEN,
            "--opt-park",
        ][..],
        &[
            "profile",
            "--energy",
            &q16,
            "--store",
            Q16_BROKEN,
            "--opt-park",
        ][..],
    ] {
        let r = recant(args);
        assert_eq!(r.code, Exit::Usage, "{args:?}: {r:?}");
        assert!(r.err.contains(why), "{args:?}: {}", r.err);
    }

    let back = recant(&["run", &q16, "--store", Q16_END, "--backward", "--opt-park"]);
    assert_ok_clean(&back, "q16 backward");
    assert!(
        back.out
            .contains("[98304, 163840, 0, 0, 0, 0, 0, 0, 0, 0, 0]"),
        "{}",
        back.out
    );
}

fn verify_budgets_loops_and_composition() {
    let budgeted = Temp::with("opt-park-z3-budget.rc", BUDGETED_PARK);
    let b = recant(&["build", path(budgeted.path()), "--opt-park"]);
    assert_eq!(b.code, Exit::Ok, "{b:?}");
    assert!(!b.out.contains("PARK"), "{}", b.out);
    assert!(
        b.err.contains(NO_PARK) && b.err.contains("parks<=0"),
        "{}",
        b.err
    );

    let nested = scoped("nested_locals.rc");
    let ext = Temp::with(
        "opt-park-z3.budgets",
        "spec/lang/examples/scoped/nested_locals.rc main parks<=0\n",
    );
    let ext_b = recant(&[
        "build",
        &nested,
        "--budgets",
        path(ext.path()),
        "--opt-park",
    ]);
    assert_eq!(ext_b.code, Exit::Ok, "{ext_b:?}");
    assert!(!ext_b.out.contains("PARK"), "{}", ext_b.out);
    assert!(
        ext_b.err.contains(NO_PARK) && ext_b.err.contains("parks<=0"),
        "{}",
        ext_b.err
    );

    for looped in ["iir_biquad_q14.rc", "siphash_round.rc"] {
        let f = scoped(looped);
        let with = recant(&["build", &f, "--opt-park"]);
        let plain = recant(&["build", &f]);
        assert_eq!((with.code, &with.out), (Exit::Ok, &plain.out), "{looped}");
        assert!(
            with.err.contains(NO_PARK) && with.err.contains("holds a loop"),
            "{looped}: {}",
            with.err
        );
    }

    let bfly = scoped("fft_bfly_q15.rc");
    let opt_park_sched = recant(&[
        "run",
        &bfly,
        "--store",
        BFLY_START,
        "--round-trip",
        "--engine",
        "both",
        "--json",
        "--opt",
        "--opt-park",
        "--opt-sched",
    ]);
    assert_ok_clean(&opt_park_sched, "bfly opt+park+sched");
    assert!(
        opt_park_sched.out.contains("\"passed\":true"),
        "{}",
        opt_park_sched.out
    );
    assert!(
        opt_park_sched
            .out
            .contains("\"opt\":true,\"opt_park\":true,\"opt_sched\":true,\"start\":"),
        "{}",
        opt_park_sched.out
    );

    let dot = dot_fixture();
    let quad_build = recant(&[
        "build",
        &dot,
        "--opt",
        "--opt-pebble",
        "--opt-park",
        "--opt-sched",
        "--json",
    ]);
    assert_ok_clean(&quad_build, "dot quad build");
    assert!(quad_build.out.contains("BURN "), "{}", quad_build.out);
    assert!(
        quad_build
            .out
            .contains(",\"opt_pebble\":true,\"opt_park\":true,\"opt_sched\":true,\"asm\":"),
        "{}",
        quad_build.out
    );

    let quad_run = recant(&[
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
    assert_ok_clean(&quad_run, "dot quad run");
    assert!(
        quad_run
            .out
            .ends_with(",\"opt_pebble\":true,\"opt_park\":true,\"opt_sched\":true}\n"),
        "{}",
        quad_run.out
    );

    let quad_admits = recant(&[
        "run",
        &dot,
        "--store",
        DOT_BROKEN,
        "--opt",
        "--opt-pebble",
        "--opt-park",
        "--opt-sched",
    ]);
    assert_eq!(quad_admits.code, Exit::Usage, "{quad_admits:?}");
    assert!(
        quad_admits.err.contains("--opt-pebble:"),
        "{}",
        quad_admits.err
    );

    let both_pass = Temp::with("opt-pebble-park-sched.rc", PEBBLE_AND_PARK);
    let bp = path(both_pass.path());
    let park_only_admits = recant(&["run", bp, "--store", "1,2,3,4,5,6,0,9,7", "--opt-park"]);
    assert_eq!(park_only_admits.code, Exit::Usage, "{park_only_admits:?}");
    assert!(
        park_only_admits
            .err
            .contains("--opt-park: the start store breaks main's entry contract, which the NullZero parks assume (`out` is 9)"),
        "{}",
        park_only_admits.err
    );

    let both_build = recant(&[
        "build",
        bp,
        "--opt",
        "--opt-pebble",
        "--opt-park",
        "--opt-sched",
        "--json",
    ]);
    assert_ok_clean(&both_build, "pebble+park+sched build");
    assert!(both_build.out.contains("BURN "), "{}", both_build.out);
    assert!(family_park_count(&both_build.out) > 0, "{}", both_build.out);

    let both_zb = recant(&[
        "build",
        bp,
        "--opt",
        "--opt-pebble",
        "--opt-park",
        "--opt-sched",
        "--zero-burn",
    ]);
    assert_eq!(both_zb.code, Exit::Diagnostics, "{both_zb:?}");

    let both_run = recant(&[
        "run",
        bp,
        "--store",
        "1,2,3,4,5,6,0,0,7",
        "--engine",
        "both",
        "--json",
        "--opt",
        "--opt-pebble",
        "--opt-park",
        "--opt-sched",
    ]);
    assert_ok_clean(&both_run, "pebble+park+sched run");
    assert!(both_run.out.contains("\"passed\":true"), "{}", both_run.out);
}

pub(crate) fn verify_with_solver() {
    verify_peak_only_kernels();
    verify_nullzero_q16_sat_and_admits();
    verify_budgets_loops_and_composition();
}
