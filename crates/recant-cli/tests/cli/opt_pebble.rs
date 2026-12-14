use crate::support::{Ran, Temp, examples_dir, no_tools, recant, recant_native, recant_tools};
use recant_cli::exit::Exit;
use recant_cli::opt_pebble::{NEEDS_OPT, NOT_LIFTED};
use std::path::{Path, PathBuf};
use std::time::Instant;

const START: &str = "1,2,3,4,5,6,0,0";
const END: &str = "1,2,3,4,5,6,0,32";
const NO_BURN: &str = "recant: warning: --opt-pebble: no burn: ";

const LOOPED: &str = "\
h k out

procedure mix
  for r = 1 to 4 do
    h += k + r
  rof

procedure main
  requires h == 0
  call mix;
  out ^= h;
  uncall mix
";

const BUDGETED: &str = "\
x0 x1 x2 x6 x7

procedure dot
  x6 += x0 * x1;
  x6 += x1 * x2;
  x6 += x2 * x0

#[budget(erased_bits <= 0)]
procedure main
  requires x6 == 0
  call dot;
  x7 ^= x6;
  uncall dot
";

const UNDECIDED: &str = "\
d0 d1 d2 d3 a0 a1 a2 o0 o1

procedure p0
  a2 ^= 8;
  if d3 < 1 then
    a2 ^= d2 + a1
  else
    a2 ^= d1 + 5
  fi d3 < 1;
  if d1 < 3 then
    a2 ^= d3 ^ d0
  else
    a2 -= d3 * d3
  fi d1 < 3;
  a2 += d0;
  a2 -= 7;
  if d3 < 5 then
    a2 ^= d2 + a1
  else
    a2 -= d0
  fi d3 < 5

procedure main
  requires a0 == 0
  requires a1 == 0
  requires a2 == 0
  call p0;
  uncall p0;
  o0 ^= 5;
  o0 += d1;
  call p0;
  uncall p0
";

fn dot() -> String {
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

fn pebbled(args: &[&str]) -> Ran {
    recant(&[args, &["--opt", "--opt-pebble"]].concat())
}

fn passes(args: &[&str]) -> Ran {
    recant(&[args, &["--opt"]].concat())
}

fn native(args: &[&str]) -> Ran {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("native-opt-pebble");
    std::fs::create_dir_all(&d).expect("a temporary directory");
    let all = [
        &["run"],
        args,
        &["--opt", "--opt-pebble", "--engine", "native"],
    ]
    .concat();
    recant_native(&all, &d, None)
}

#[test]
fn without_the_solver_nothing_is_burned_and_a_warning_says_why() {
    let looped = Temp::with("looped.rc", LOOPED);
    for p in [dot(), path(looped.path()).to_owned()] {
        let with = offline(&["build", &p, "--opt", "--opt-pebble"]);
        let without = offline(&["build", &p, "--opt"]);
        assert_eq!((with.code, &with.out), (Exit::Ok, &without.out), "{p}");
        assert!(
            with.err.contains(&format!(
                "{NO_BURN}a burn needs its certificate, and there is no Z3"
            )),
            "{p}: {}",
            with.err
        );
    }
    let mir = offline(&["mir", &dot(), "--opt", "--opt-pebble"]);
    assert_eq!(mir.out, offline(&["mir", &dot(), "--opt"]).out);
    let json = offline(&["build", &dot(), "--opt", "--opt-pebble", "--json"]);
    assert!(json.out.contains(",\"opt_pebble\":true,"), "{}", json.out);
    let run = offline(&[
        "run",
        &dot(),
        "--store",
        START,
        "--json",
        "--opt",
        "--opt-pebble",
    ]);
    assert!(run.out.ends_with(",\"opt_pebble\":true}\n"), "{}", run.out);
    let plain = offline(&["run", &dot(), "--store", START, "--json", "--opt"]);
    assert!(!plain.out.contains("opt_pebble"), "{}", plain.out);
}

#[test]
fn a_program_with_no_candidate_is_byte_identical_and_still_round_trips() {
    let dir = examples_dir();
    let scoped = dir.join("scoped");
    let mut files: Vec<PathBuf> = ["nested_locals.rc", "arx_hash.rc", "chacha_qr_proc.rc"]
        .iter()
        .map(|f| scoped.join(f))
        .collect();
    files.extend(
        [
            "dot_product.rc",
            "fibonacci.rc",
            "linear_layer.rc",
            "spill_call.rc",
        ]
        .iter()
        .map(|f| dir.join(f)),
    );
    for f in &files {
        let p = path(f);
        let with = offline(&["build", p, "--opt", "--opt-pebble"]);
        let without = offline(&["build", p, "--opt"]);
        assert_eq!(with.code, Exit::Ok, "{p}: {with:?}");
        assert_eq!(with.out, without.out, "{p}");
        assert_eq!(with.err, without.err, "{p}");
    }
    let nested = path(&files[0]).to_owned();
    let trip = offline(&[
        "run",
        &nested,
        "--store",
        "3,4,0,0,0,0",
        "--round-trip",
        "--opt",
        "--opt-pebble",
    ]);
    assert_eq!(trip.code, Exit::Ok, "{trip:?}");
    assert_eq!(trip.out, "[3, 4, 0, 25, 0, 0]\nroundtrip: ok\n");
}

#[test]
fn the_step_is_fail_closed() {
    for cmd in ["mir", "build", "run", "profile"] {
        let r = recant(&[cmd, &dot(), "--opt-pebble"]);
        assert_eq!(r.code, Exit::Usage, "{cmd}: {r:?}");
        assert!(r.err.contains(NEEDS_OPT), "{cmd}: {}", r.err);
    }
    let lifted = recant(&["profile", "k.ll", "--lift", "f", "--opt", "--opt-pebble"]);
    assert_eq!(lifted.code, Exit::Usage, "{lifted:?}");
    assert!(lifted.err.contains(NOT_LIFTED), "{}", lifted.err);
    let one_mhz = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../recant-energy/params/stage2_1mhz.params")
        .display()
        .to_string();
    let uncalibrated = "--opt-pebble: `stage2-1MHz` is not CALIBRATED";
    let r = offline(&[
        "profile",
        "--energy",
        "--params",
        &one_mhz,
        &dot(),
        "--store",
        START,
        "--opt",
        "--opt-pebble",
    ]);
    assert_eq!(r.code, Exit::Usage, "{r:?}");
    assert!(r.err.contains(uncalibrated), "{}", r.err);
    let project = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("opt-pebble-1mhz");
    std::fs::create_dir_all(&project).expect("a project directory");
    std::fs::write(
        project.join("recant.toml"),
        "[package]\nname = \"p\"\nversion = \"1\"\n[energy]\nparams = \"set.params\"\n",
    )
    .expect("recant.toml");
    std::fs::write(
        project.join("set.params"),
        include_str!("../../../recant-energy/params/stage2_1mhz.params"),
    )
    .expect("set.params");
    let src = std::fs::read_to_string(dot()).expect("the fixture");
    std::fs::write(project.join("dot.rc"), &src).expect("dot.rc");
    let r = offline(&[
        "build",
        path(&project.join("dot.rc")),
        "--opt",
        "--opt-pebble",
    ]);
    assert_eq!(r.code, Exit::Usage, "{r:?}");
    assert!(r.err.contains(uncalibrated), "{}", r.err);
}

#[test]
fn a_burn_that_breaks_a_declared_budget_is_dropped() {
    let budgeted = Temp::with("budgeted.rc", BUDGETED);
    let p = path(budgeted.path());
    for run in [
        offline(&["build", p, "--opt", "--opt-pebble"]),
        recant(&["build", p, "--opt", "--opt-pebble"]),
    ] {
        assert_eq!(run.code, Exit::Ok, "{run:?}");
        assert!(!run.out.contains("BURN"), "{}", run.out);
        assert_eq!(run.err.matches(NO_BURN).count(), 1, "{}", run.err);
        let line = run
            .err
            .lines()
            .find(|l| l.starts_with(NO_BURN))
            .expect("one line");
        assert!(
            line.starts_with(&format!("{NO_BURN}it breaks a declared budget: "))
                && line.contains(
                    "main block 0 statement 2: R-NRG-003 over-budget: `main` is over its budget erased_bits<=0"
                ),
            "{line}"
        );
    }
}

#[test]
fn the_help_says_a_built_program_assumes_the_contract() {
    let help = recant(&["--help"]);
    assert_eq!(help.code, Exit::Ok, "{help:?}");
    let text = help.out.split_whitespace().collect::<Vec<_>>().join(" ");
    for want in [
        "Without Z3 nothing is burned",
        "run and profile refuse a start store that breaks it (exit 2), and a program that build writes is right only from starts that meet it",
        "a burned program's --backward and --round-trip stop with SHorizon",
    ] {
        assert!(text.contains(want), "{want}");
    }
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn with_the_solver_the_fixture_burns_x6_in_place_of_its_uncall() {
    let (with, without) = (pebbled(&["build", &dot()]), passes(&["build", &dot()]));
    assert_eq!((with.code, with.err.as_str()), (Exit::Ok, ""), "{with:?}");
    assert!(with.out.contains("BURN r7"), "{}", with.out);
    assert!(!without.out.contains("BURN"), "{}", without.out);
    assert!(with.out.lines().count() < without.out.lines().count());
    let c = pebbled(&["build", &dot(), "--emit", "c"]);
    let plain = passes(&["build", &dot(), "--emit", "c"]);
    assert_eq!(c.code, Exit::Ok, "{c:?}");
    assert_eq!(
        c.out.matches("= 0u;").count(),
        plain.out.matches("= 0u;").count() + 1,
        "{}",
        c.out
    );
    let stats = pebbled(&["build", &dot(), "--stats", "-o", "/dev/null"]);
    assert!(stats.out.contains("burn 2,"), "{}", stats.out);
    let gated = pebbled(&["build", &dot(), "--zero-burn"]);
    assert_eq!(gated.code, Exit::Diagnostics, "{gated:?}");
    let mir = pebbled(&["mir", &dot()]);
    assert!(mir.out.contains("%23 := burn %14\n"), "{}", mir.out);
    let energy = pebbled(&["profile", "--energy", &dot(), "--store", START]);
    assert_eq!(energy.code, Exit::Ok, "{energy:?}");
    assert!(
        energy
            .out
            .contains("counts: forward 4, uncompute 0, burn 1, park 0, memory 0, control 3"),
        "{}",
        energy.out
    );
    let core = pebbled(&["profile", "--core", &dot(), "--store", START]);
    let plain = passes(&["profile", "--core", &dot(), "--store", START]);
    assert_eq!(core.code, Exit::Ok, "{core:?}");
    assert!(
        core.out.contains("erased words: 1, 32 bits"),
        "{}",
        core.out
    );
    assert!(
        plain.out.contains("erased words: 0, 0 bits"),
        "{}",
        plain.out
    );
    let cycles = |r: &Ran| -> u64 {
        let line = r
            .out
            .lines()
            .find(|l| l.starts_with("run: "))
            .expect("a run line");
        line[5..line.find(" cycles").expect("cycles")]
            .parse()
            .expect("a count")
    };
    assert!(
        cycles(&core) < cycles(&plain),
        "{}\n{}",
        core.out,
        plain.out
    );
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn with_the_solver_a_burned_program_runs_on_every_engine_from_starts_that_meet_the_contract() {
    let end = "[1, 2, 3, 4, 5, 6, 0, 32]\n";
    let both = pebbled(&["run", &dot(), "--store", START, "--engine", "both"]);
    assert_eq!(
        (both.code, both.out.as_str()),
        (
            Exit::Ok,
            format!("mir: {end}emu: {end}engines: match\n").as_str()
        ),
        "{both:?}"
    );
    let n = native(&[&dot(), "--store", START]);
    assert_eq!((n.code, n.out.as_str()), (Exit::Ok, end), "{n:?}");
    for engine in ["mir", "emu"] {
        let back = pebbled(&[
            "run",
            &dot(),
            "--store",
            END,
            "--backward",
            "--engine",
            engine,
        ]);
        assert_eq!(
            (back.code, back.out.as_str()),
            (Exit::Stop, "stop SHorizon\n"),
            "{engine}: {back:?}"
        );
        let plain = passes(&[
            "run",
            &dot(),
            "--store",
            END,
            "--backward",
            "--engine",
            engine,
        ]);
        assert_eq!(
            plain.out, "[1, 2, 3, 4, 5, 6, 0, 0]\n",
            "{engine}: {plain:?}"
        );
    }
    let back = native(&[&dot(), "--store", END, "--backward"]);
    assert_eq!(
        (back.code, back.out.as_str()),
        (Exit::Stop, "stop SHorizon\n"),
        "{back:?}"
    );
    let trip = pebbled(&["run", &dot(), "--store", START, "--round-trip"]);
    assert_eq!(trip.code, Exit::Diagnostics, "{trip:?}");
    assert!(
        trip.out
            .contains("roundtrip: failed (backward: stop SHorizon)"),
        "{}",
        trip.out
    );
    let kept = passes(&["run", &dot(), "--store", START, "--round-trip"]);
    assert_eq!(kept.code, Exit::Ok, "{kept:?}");
    let broken = "1,2,3,4,5,6,9,0";
    let why = "recant: --opt-pebble: the start store breaks main's entry contract, which the burns assume (`x6` is 9); start those words at 0, or run without --opt-pebble\n";
    for r in [
        pebbled(&["run", &dot(), "--store", broken]),
        pebbled(&["run", &dot(), "--store", broken, "--engine", "both"]),
        pebbled(&["run", &dot(), "--store", broken, "--round-trip"]),
        native(&[&dot(), "--store", broken]),
        pebbled(&["profile", &dot(), "--store", broken]),
        pebbled(&["profile", "--core", &dot(), "--store", broken]),
    ] {
        assert_eq!(
            (r.code, r.out.as_str(), r.err.as_str()),
            (Exit::Usage, "", why),
            "{r:?}"
        );
    }
    let plain = passes(&["run", &dot(), "--store", broken]);
    assert_eq!(plain.out, "[1, 2, 3, 4, 5, 6, 9, 41]\n", "{plain:?}");
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn with_the_solver_a_burn_is_kept_only_when_its_certificate_proves() {
    let looped = Temp::with("looped.rc", LOOPED);
    let undecided = Temp::with("undecided.rc", UNDECIDED);
    for (t, why) in [
        (&looped, "procedure `mix` holds a loop"),
        (
            &undecided,
            "its certificate is not decided within the resource limit",
        ),
    ] {
        let p = path(t.path());
        let started = Instant::now();
        let refused = pebbled(&["build", p]);
        let secs = started.elapsed().as_secs();
        assert!(secs < 60, "{p}: {secs} s");
        let plain = passes(&["build", p]);
        assert_eq!(
            (refused.code, &refused.out),
            (Exit::Ok, &plain.out),
            "{refused:?}"
        );
        assert!(
            refused.err.contains(NO_BURN) && refused.err.contains(why),
            "{p}: {}",
            refused.err
        );
        assert!(!refused.err.contains("Unknown("), "{}", refused.err);
    }
}
