//! Every `// run:` line of spec/lang/examples through `recant run`, on
//! R-MIR and on the emulator, forward and backward, as written and with
//! `--opt`; `mir` and `build` give the stage crates' text, and the built
//! assembly assembles.

use crate::support::{Temp, csv, examples, no_tools, recant, recant_tools};
use recant_ast::runs::{Outcome, outcome};
use recant_backend::compile;
use recant_cli::certify::NO_Z3;
use recant_cli::exit::Exit;
use recant_emu::asm::assemble;
use recant_mir::interp::Stop;
use recant_mir::{lower::lower, print::print, wf};
use recant_opt::pipeline::optimize;
use std::path::Path;

/// Fuel and budget for running again a line that stops with `SFuel`: on
/// the emulator (no fuel) it has the outcome of the run with more fuel.
const GENEROUS: u32 = 64;

/// `recant run FILE --store START` with `flags`: the printed outcome, and
/// the exit code that goes with it.
fn run(file: &Path, start: &[u32], flags: &[&str]) -> Outcome {
    let store = csv(start);
    let mut args = vec!["run", file.to_str().expect("UTF-8 path"), "--store", &store];
    args.extend(flags);
    // `--opt` without the solver (its paths with the solver are in `opt.rs`)
    let r = match flags.contains(&"--opt") {
        true => recant_tools(&args, &no_tools()),
        false => recant(&args),
    };
    let got = outcome(&r.out).unwrap_or_else(|e| panic!("{args:?}: {e}: {r:?}"));
    let code = match got {
        Outcome::Ok(_) => Exit::Ok,
        Outcome::Stop(_) => Exit::Stop,
    };
    assert_eq!(r.code, code, "{args:?}: {r:?}");
    assert_eq!(r.out.lines().count(), 1, "{args:?}: one line: {r:?}");
    got
}

/// Representative Tier 1 example files covering calls/swaps, crypto,
/// arithmetic, expressions, recursion/fuel, and assertion/fuel stops.
const TIER1_SAMPLE: &[&str] = &[
    "call_swap.rc",
    "chacha_quarter_round.rc",
    "dot_product.rc",
    "expressions.rc",
    "fibonacci.rc",
    "loop_stops.rc",
];

/// A representative sample of run lines as written;
/// `tier2_every_run_line_holds_with_opt_on_both_engines_forward_and_backward`
/// runs every run line with `--opt` (`recant_opt::pipeline`).
#[test]
fn every_run_line_sample_holds_on_both_engines_forward_and_backward() {
    run_lines(&[], Some(TIER1_SAMPLE));
}

/// Every run line with `--opt` (optimized by `recant_opt::pipeline`).
#[test]
#[ignore = "tier2"]
fn tier2_every_run_line_holds_with_opt_on_both_engines_forward_and_backward() {
    let _budget = recant_meter_budgets::budget!();
    run_lines(&["--opt"], None);
}

/// Run lines (all or only those in `only`) with the extra flags `opt`.
fn run_lines(opt: &[&str], only: Option<&[&str]>) {
    let (mut lines, mut finished, mut fuel, mut stops) = (0, 0, 0, 0);
    let emu = [&["--engine", "emu"][..], opt].concat();
    for ex in examples() {
        if only.is_some_and(|files| !files.contains(&ex.file.as_str())) {
            continue;
        }
        for r in &ex.runs {
            let name = format!("{} {:?} {opt:?}", ex.file, r.start);
            let (f, b) = (r.fuel.to_string(), r.budget.to_string());
            let mir = [&["--fuel", f.as_str(), "--budget", b.as_str()][..], opt].concat();
            assert_eq!(run(&ex.path, &r.start, &mir), r.want, "{name}: mir");
            // the emulator has no fuel: a line that stops with SFuel has
            // the outcome of the same run with more fuel
            let on_emu = match &r.want {
                Outcome::Stop(why) if why == Stop::Fuel.name() => {
                    fuel += 1;
                    let more = generous(&ex.path, &r.start, opt);
                    assert_ne!(
                        more, r.want,
                        "{name}: still SFuel at fuel and budget {GENEROUS}"
                    );
                    more
                }
                want => want.clone(),
            };
            assert_eq!(run(&ex.path, &r.start, &emu), on_emu, "{name}: emu");
            lines += 1;
            let Outcome::Ok(end) = &r.want else {
                stops += 1;
                continue;
            };
            // backward from the result gives the start, on both engines
            let back = Outcome::Ok(r.start.clone());
            let mir_back = [&mir[..], &["--backward"]].concat();
            assert_eq!(run(&ex.path, end, &mir_back), back, "{name}: mir back");
            let emu_back = [&emu[..], &["--backward"]].concat();
            assert_eq!(run(&ex.path, end, &emu_back), back, "{name}: emu back");
            // with no fuel the inverse program stops at once
            let none = run(
                &ex.path,
                end,
                &[&["--backward", "--fuel", "0"][..], opt].concat(),
            );
            assert_eq!(none, Outcome::Stop(Stop::Fuel.name().into()), "{name}");
            finished += 1;
        }
    }
    eprintln!("{lines} run lines: {finished} finished, {stops} stops ({fuel} SFuel)");
    assert!(
        finished > 0 && stops > fuel && fuel > 0,
        "every kind of line is there"
    );
}

/// R-MIR at [`GENEROUS`] fuel and budget, with `flags`.
fn generous(file: &Path, start: &[u32], flags: &[&str]) -> Outcome {
    let g = GENEROUS.to_string();
    run(
        file,
        start,
        &[&["--fuel", &g, "--budget", &g], flags].concat(),
    )
}

/// Backward from each line's start store (no stated result): where R-MIR
/// finishes or stops with `SAssert` at generous fuel, the emulator gives
/// the same (recant-backend README, Stops); some of these runs stop.
#[test]
fn backward_from_every_start_the_engines_agree() {
    let (mut agreed, mut stops) = (0, 0);
    for ex in examples() {
        for r in &ex.runs {
            let mir = generous(&ex.path, &r.start, &["--backward"]);
            if mir == Outcome::Stop(Stop::Fuel.name().into()) {
                continue;
            }
            let emu = run(&ex.path, &r.start, &["--backward", "--engine", "emu"]);
            assert_eq!(emu, mir, "{} {:?} backward", ex.file, r.start);
            agreed += 1;
            stops += usize::from(matches!(mir, Outcome::Stop(_)));
        }
    }
    assert!(agreed > 0 && stops > 0, "{agreed} agree, {stops} stop");
}

/// `mir` and `build` print the stage crates' text, and with `--opt` the
/// text of the module `recant_opt::pipeline::optimize` gives.
#[test]
fn mir_and_build_print_the_stage_crates_text() {
    for opt in [false, true] {
        stage_text(opt);
    }
}

fn stage_text(opt: bool) {
    let flag: &[&str] = if opt { &["--opt"] } else { &[] };
    for ex in examples() {
        let p = ex.path.to_str().expect("UTF-8 path");
        let prog = recant_syntax::parse(&ex.src).expect("the example parses");
        let lowered = lower(&prog).expect("the example checks");
        let m = if opt { optimize(&lowered).0 } else { lowered };
        // `--opt` without the solver: one warning line on stderr (the
        // solver's paths are in `opt.rs`)
        let go = |args: &[&str]| match opt {
            true => recant_tools(args, &no_tools()),
            false => recant(args),
        };
        let quiet = |err: &str| match opt {
            true => err.starts_with(NO_Z3) && err.lines().count() == 1,
            false => err.is_empty(),
        };
        let mir = go(&[&["mir", p][..], flag].concat());
        assert!(
            mir.code == Exit::Ok && quiet(&mir.err),
            "{}: {mir:?}",
            ex.file
        );
        assert_eq!(mir.out, print(&m), "{}", ex.file);
        let built = go(&[&["build", p][..], flag].concat());
        assert!(
            built.code == Exit::Ok && quiet(&built.err),
            "{}: {built:?}",
            ex.file
        );
        let c = wf::check(&m).expect("the lowered example is well formed");
        let asm = compile(&c).expect("the example compiles").asm;
        assert_eq!(built.out, asm, "{}", ex.file);
        let a = assemble(&built.out).unwrap_or_else(|e| panic!("{}: {e}", ex.file));
        let halt = recant_backend::Target::Main.exit();
        assert!(a.labels.contains_key(&halt), "{}", ex.file);
        let out = Temp::new(&format!("build-{}.s", ex.file));
        let to = go(&[
            &["build", p, "-o", out.path().to_str().expect("UTF-8")][..],
            flag,
        ]
        .concat());
        assert!(
            to.code == Exit::Ok && to.out.is_empty() && quiet(&to.err),
            "{to:?}"
        );
        let written = std::fs::read_to_string(out.path()).expect("-o writes the file");
        assert_eq!(written, built.out, "{}: -o", ex.file);
    }
}

/// Without `--store` the store is all 0, and the defaults are the run
/// lines' (a line without `with` runs at the same fuel and budget).
#[test]
fn defaults_are_a_zero_store_and_the_run_line_defaults() {
    use recant_ast::runs::DEFAULT_BUDGET;
    use recant_ast::runs::DEFAULT_FUEL;
    for ex in examples() {
        let p = ex.path.to_str().expect("UTF-8 path");
        let prog = recant_syntax::parse(&ex.src).expect("the example parses");
        let zeros = vec![0; prog.vars.len()];
        let (f, b) = (DEFAULT_FUEL.to_string(), DEFAULT_BUDGET.to_string());
        let stated = run(&ex.path, &zeros, &["--fuel", &f, "--budget", &b]);
        let bare = recant(&["run", p]);
        assert_eq!(outcome(&bare.out), Ok(stated), "{}: {bare:?}", ex.file);
    }
}

/// A store with a data memory (`--store W,W m W,W`) runs on the R-MIR
/// engine and on the emulator, compiled with the store's memory size
/// (#329), to the same result; a program without memory takes no extra
/// words.
#[test]
fn a_memory_store_runs_on_r_mir() {
    let dir = crate::support::examples_dir();
    let file = dir.join("memory/array_reverse.rc");
    let p = file.to_str().expect("UTF-8 path");
    let store = "0,3,0,2 m 10,20,30,40";
    let r = recant(&["run", p, "--store", store, "--budget", "8"]);
    assert_eq!(
        (r.code, r.out.as_str()),
        (Exit::Ok, "[2, 1, 0, 2, 40, 30, 20, 10]\n"),
        "{r:?}"
    );
    let emu = recant(&["run", p, "--store", store, "--engine", "emu"]);
    assert_eq!(
        (emu.code, emu.out.as_str()),
        (r.code, r.out.as_str()),
        "{emu:?}"
    );
    let plain = dir.join("sum_loop.rc");
    let q = plain.to_str().expect("UTF-8 path");
    let wide = recant(&["run", q, "--store", "0,0,5 m 1"]);
    assert_eq!(wide.code, Exit::Usage, "{wide:?}");
}

/// A memory, park or burn run that stops prints the same stop and exits
/// the same way on both engines (recant-backend README, Stops): the bounds
/// guard's TMem is `stop SMem`, TNull `stop SNull`, THorizon `stop
/// SHorizon`. A program that could stop with `SParked` (TPark) is refused
/// before it runs ([`a_parked_access_is_refused_before_any_run`]);
/// recant-backend's tests/memory has TPark.
#[test]
fn a_stopping_memory_run_is_the_same_stop_on_both_engines() {
    let dir = crate::support::examples_dir().join("memory");
    let cases: [(&str, &str, &[&str], &str); 3] = [
        (
            "array_reverse.rc",
            "0,5,0,2 m 10,20,30,40",
            &[],
            "stop SMem\n",
        ),
        ("call_park.rc", "1,7,4", &[], "stop SNull\n"),
        ("burn.rc", "0,3", &["--backward"], "stop SHorizon\n"),
    ];
    for (file, store, flags, want) in cases {
        let f = dir.join(file);
        let p = f.to_str().expect("UTF-8 path");
        for engine in [&["--budget", "8"][..], &["--engine", "emu"]] {
            let args = [&["run", p, "--store", store][..], flags, engine].concat();
            let r = recant(&args);
            assert_eq!(
                (r.code, r.out.as_str()),
                (Exit::Stop, want),
                "{args:?}: {r:?}"
            );
        }
    }
}

/// The examples written to stop with `SParked` are refused by the
/// park-flag check (recant-mir's `park`): `check` names the code, and
/// `run` (on both engines) and `build` stop at the diagnostics.
#[test]
fn a_parked_access_is_refused_before_any_run() {
    let dir = crate::support::examples_dir().join("memory");
    for (file, code) in [
        ("park_stops.rc", "R-CHG-001 parked-access"),
        ("park_cross.rc", "R-CHG-003 wake-mode"),
        ("parked_bounds.rc", "R-CHG-005 join-flags"),
    ] {
        let f = dir.join(file);
        let p = f.to_str().expect("UTF-8 path");
        let commands: [&[&str]; 5] = [
            &["check", p],
            &["build", p, "--msize", "4"],
            &["run", p],
            &["run", p, "--engine", "emu"],
            &["run", p, "--backward"],
        ];
        for args in commands {
            let r = recant(args);
            assert_eq!(
                (r.code, r.out.as_str()),
                (Exit::Diagnostics, ""),
                "{args:?}"
            );
            assert!(r.err.contains(code), "{args:?}: {r:?}");
        }
    }
}

/// `recant build` of a program that uses the data memory needs `--msize`
/// and names it when it is missing or 0; with it, the program has the bounds
/// guard and a data memory past `msize`. A program without memory needs
/// no `--msize`.
#[test]
fn build_of_a_memory_program_needs_msize() {
    let dir = crate::support::examples_dir().join("memory");
    let f = dir.join("array_reverse.rc");
    let p = f.to_str().expect("UTF-8 path");
    let bare = recant(&["build", p]);
    assert_eq!(bare.code, Exit::Usage, "{bare:?}");
    assert!(bare.err.contains("--msize"), "{bare:?}");
    let zero = recant(&["build", p, "--msize", "0"]);
    assert_eq!(zero.code, Exit::Usage, "{zero:?}");
    assert!(zero.err.contains("--msize must be at least 1"), "{zero:?}");
    let sized = recant(&["build", p, "--msize", "4"]);
    assert_eq!(sized.code, Exit::Ok, "{sized:?}");
    assert!(
        sized.out.contains(".mem 4100\n")
            && sized.out.contains("SRLX")
            && sized.out.contains("ORX"),
        "{sized:?}"
    );
    let non_pow2 = recant(&["build", p, "--msize", "5"]);
    assert_eq!(non_pow2.code, Exit::Ok, "{non_pow2:?}");
    assert!(
        non_pow2.out.contains(".mem 4101\n") && non_pow2.out.contains("SLTUX"),
        "{non_pow2:?}"
    );
    let parks = dir.join("park_wake.rc");
    let r = recant(&["build", parks.to_str().expect("UTF-8 path")]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
}

/// Every `// run:` line of `spec/lang/examples/scoped/*.rc` runs forward and
/// backward through `recant run` on both R-MIR and the emulator (handling
/// memory stores like `fir.rc` with `--store VARS m MEM`).
#[test]
fn scoped_examples_run_forward_and_backward_on_both_engines() {
    let dir = crate::support::examples_dir().join("scoped");
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .expect("spec/lang/examples/scoped exists")
        .map(|e| e.expect("entry").path())
        .filter(|p| p.extension().is_some_and(|x| x == "rc"))
        .collect();
    files.sort();
    assert!(files.len() >= 11, "scoped examples exist: {}", files.len());
    let mut lines = 0usize;
    for path in files {
        let mut src = std::fs::read_to_string(&path).expect("readable");
        if let Err(ds) = recant_syntax::parse_file_checked(&path, &src)
            && ds.iter().all(|d| d.code == recant_ast::diag::Code::NoMain)
        {
            assert!(recant_ast::runs::runs(&src).unwrap().is_empty());
            assert!(recant_syntax::edition::is_modern(
                &recant_syntax::lexer::lex(&src).tokens
            ));
            src.push_str("\nfn main() {}\n");
        }
        let nvars = recant_syntax::parse_file(&path, &src)
            .expect("parses")
            .vars
            .len();
        let store_arg = |ws: &[u32]| -> String {
            match ws.len() > nvars {
                true => format!("{} m {}", csv(&ws[..nvars]), csv(&ws[nvars..])),
                false => csv(ws),
            }
        };
        let p = path.to_str().expect("UTF-8 path");
        let (vars, memory) = crate::support::declared(&path, &src).expect("it checks");
        for r in recant_ast::runs::runs(&src).expect("run lines") {
            let r = r.filled(&vars, memory).expect("every variable");
            let name = format!("{} {:?}", path.display(), r.start);
            let start = store_arg(&r.start);
            let (f, b) = (r.fuel.to_string(), r.budget.to_string());
            let run_one = |store: &str, extra: &[&str]| -> Outcome {
                let mut args = vec!["run", p, "--store", store];
                args.extend(extra);
                let out = recant(&args);
                let got = outcome(&out.out).unwrap_or_else(|e| panic!("{args:?}: {e}: {out:?}"));
                let want_code = match got {
                    Outcome::Ok(_) => Exit::Ok,
                    Outcome::Stop(_) => Exit::Stop,
                };
                assert_eq!(out.code, want_code, "{args:?}: {out:?}");
                got
            };
            let mir_flags = ["--fuel", f.as_str(), "--budget", b.as_str()];
            assert_eq!(run_one(&start, &mir_flags), r.want, "{name}: mir");
            let on_emu = match &r.want {
                Outcome::Stop(why) if why == Stop::Fuel.name() => {
                    run_one(&start, &["--fuel", "64", "--budget", "64"])
                }
                want => want.clone(),
            };
            assert_eq!(run_one(&start, &["--engine", "emu"]), on_emu, "{name}: emu");
            if let Outcome::Ok(end) = &r.want {
                let end_arg = store_arg(end);
                let back = Outcome::Ok(r.start.clone());
                let mir_back = ["--fuel", f.as_str(), "--budget", b.as_str(), "--backward"];
                assert_eq!(run_one(&end_arg, &mir_back), back, "{name}: mir back");
                assert_eq!(
                    run_one(&end_arg, &["--engine", "emu", "--backward"]),
                    back,
                    "{name}: emu back"
                );
            }
            lines += 1;
        }
    }
    assert!(lines >= 26, "all scoped run lines executed: {lines}");
}

/// The first `#44` Stdlib v0 native `.rc` kernel, CRC-32, matches
/// `recant-workloads` bit for bit on both R-MIR and the PISA-T emulator.
#[test]
fn stdlib_v0_scoped_kernels_match_recant_workloads_golden_outputs() {
    let dir = crate::support::examples_dir().join("scoped");
    // CRC-32 ("1234", "abcd") against recant_workloads::crc32::checksum
    let crc_path = dir.join("crc32_byte.rc");
    let crc_p = crc_path.to_str().expect("UTF-8 path");
    for msg in [b"1234", b"abcd"] {
        let want = recant_workloads::crc32::checksum(msg);
        let store = format!("0,0,0,0,0,0 m {},{},{},{}", msg[0], msg[1], msg[2], msg[3]);
        for engine in [&["--fuel", "10", "--budget", "3"][..], &["--engine", "emu"]] {
            let args = [&["run", crc_p, "--store", &store][..], engine].concat();
            let r = recant(&args);
            assert_eq!(r.code, Exit::Ok, "{args:?}: {r:?}");
            let Outcome::Ok(ws) = outcome(&r.out).expect("outcome") else {
                panic!("expected Ok: {r:?}");
            };
            assert_eq!(ws[2], want, "CRC-32 mismatch for {msg:?} on {engine:?}");
        }
    }

    // the PID kernel `pid_struct.rc`: `signed.rs` holds its three
    // 32-sample closed loops, Baseline A's among them, and so its run
    // lines (which `scoped_examples_run_forward_and_backward_on_both_engines`
    // runs through this binary), to recant_workloads::pid::PidQ15
}

/// Struct field `s.f` alongside declared `array s__f[1]` allocates disjoint
/// slot `s__f_1` and runs forward and backward on both engines.
#[test]
fn struct_field_and_same_mangled_array_run_forward_and_backward() {
    let prog = Temp::with(
        "struct_array_disjoint.rc",
        "struct T { f }\nstruct T s\narray s__f[1]\n\
         procedure load(v, array a[1])\n  v ^= a[0]\n\
         procedure main\n  call load(s.f, s__f)\n",
    );
    let p = prog.path().to_str().expect("UTF-8 path");
    for engine in [&[][..], &["--engine", "emu"]] {
        let fwd = [&["run", p, "--store", "10 m 7"][..], engine].concat();
        let rf = recant(&fwd);
        assert_eq!(
            (rf.code, rf.out.as_str()),
            (Exit::Ok, "[13, 7]\n"),
            "{rf:?}"
        );
        let back = [&["run", p, "--store", "13 m 7", "--backward"][..], engine].concat();
        let rb = recant(&back);
        assert_eq!(
            (rb.code, rb.out.as_str()),
            (Exit::Ok, "[10, 7]\n"),
            "{rb:?}"
        );
    }
}

/// Out-of-bounds array accesses stop with `SAssert` in both forward and
/// backward directions on both R-MIR and the emulator (never `SMem`, even
/// when the index equals `msize`).
#[test]
fn array_out_of_bounds_stops_with_assert_forward_and_backward_on_both_engines() {
    let dir = crate::support::examples_dir().join("scoped");
    let cases = [
        (
            dir.join("fir_array.rc"),
            "0,4,0,0,0,0 m 1,2,3,4,10,20,30,40",
            &["--budget", "3"][..],
        ),
        (
            dir.join("array_mix_proc.rc"),
            "305419896,4,0,0,0,0,0 m 1,2,3,4,10,20,30,40",
            &[][..],
        ),
    ];
    for (path, store, mir_extra) in cases {
        let p = path.to_str().expect("UTF-8 path");
        for dir_flag in [&[][..], &["--backward"]] {
            for engine in [mir_extra, &["--engine", "emu"][..]] {
                let args = [&["run", p, "--store", store][..], dir_flag, engine].concat();
                let r = recant(&args);
                assert_eq!(
                    (r.code, r.out.as_str()),
                    (Exit::Stop, "stop SAssert\n"),
                    "{args:?}: {r:?}"
                );
            }
        }
    }
    // indexed array update `a[idx] += 1` with `idx == msize == 4` stops with
    // `SAssert` (never `SMem`) both forward and backward on both engines
    let upd = Temp::with(
        "oob_update.rc",
        "idx\narray a[4]\nprocedure main\n  a[idx] += 1\n",
    );
    let p = upd.path().to_str().expect("UTF-8 path");
    for dir_flag in [&[][..], &["--backward"]] {
        for engine in [&[][..], &["--engine", "emu"]] {
            let args = [
                &["run", p, "--store", "4,0 m 10,20,30,40"][..],
                dir_flag,
                engine,
            ]
            .concat();
            let r = recant(&args);
            assert_eq!(
                (r.code, r.out.as_str()),
                (Exit::Stop, "stop SAssert\n"),
                "{args:?}: {r:?}"
            );
        }
    }
}

/// Multi-file `import "path.rc"` (#1023) works end-to-end across `recant check`,
/// `recant mir`, `recant build`, `recant cost`, `recant analyze`, and reports
/// `R-WF-025` cleanly on missing imports.
#[test]
fn multi_file_import_works_across_cli_commands() {
    let path = crate::support::examples_dir().join("scoped/q16_import.rc");
    let p = path.to_str().expect("UTF-8 path");

    for args in [
        &["check", p][..],
        &["mir", p],
        &["build", p],
        &["cost", p],
        &["analyze", p],
    ] {
        let r = recant(args);
        assert_eq!(r.code, Exit::Ok, "{args:?}: {r:?}");
    }

    let missing = Temp::with(
        "bad_import.rc",
        "import \"does_not_exist.rc\"\nx\nprocedure main\n  x += 1\n",
    );
    let r = recant(&["check", missing.path().to_str().expect("UTF-8")]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(r.err.contains("R-WF-025"), "{r:?}");
}
