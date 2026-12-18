//! `--opt` on its three paths (`recant_cli::certify`, over
//! `recant_opt::pipeline`): without Z3 it rewrites with the sampled check
//! only and warns on stderr; with the
//! pinned Z3 every kept rewrite is proved, and a rewrite whose
//! certificate does not prove is refused. The two solver tests are
//! `#[ignore]` (scripts/smt/setup.sh fetches Z3).

use crate::support::{Temp, examples, examples_dir, no_tools, recant, recant_tools};
use recant_cli::certify::{NO_Z3, proves};
use recant_cli::exit::Exit;
use recant_mir::ir::{BinOp, Expr, Instr, Module};
use recant_mir::{lower::lower, print::print};
use recant_opt::pipeline::{optimize, optimize_checked};
use recant_smt::solver::Z3;
use std::sync::Arc;

/// The lowered example `file`.
fn lowered(file: &str) -> Module {
    let src = std::fs::read_to_string(examples_dir().join(file)).expect("the example");
    lower(&recant_syntax::parse(&src).expect("parses")).expect("checks")
}

/// The path of example `file`.
fn path(file: &str) -> String {
    examples_dir().join(file).display().to_string()
}

#[test]
fn without_the_solver_opt_warns_and_rewrites_by_sampling() {
    let m = lowered("linear_layer.rc");
    let r = recant_tools(&["mir", &path("linear_layer.rc"), "--opt"], &no_tools());
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert!(
        r.err.starts_with(NO_Z3) && r.err.contains("not certified"),
        "{r:?}"
    );
    assert_eq!(r.out, print(&optimize(&m).0));
    assert_ne!(r.out, print(&m), "the region is rewritten");
}

/// A read of a parked value is a stop the passes do not model: without Z3,
/// the sampled check once let the e-graph delete `a += b ^ b`, and the run
/// gave [1, 2] for SParked (#319). A module that parks is not rewritten,
/// and the park-flag check refuses this one before `--opt` sees it.
#[test]
fn without_the_solver_opt_keeps_a_read_of_a_parked_value() {
    let src = "a b\nprocedure main\n  park b;\n  a += b ^ b;\n  wake b\n";
    let m = lower(&recant_syntax::parse(src).expect("parses")).expect("checks");
    assert_eq!(optimize(&m).0, m, "a module that parks is not rewritten");
    let file = Temp::with("park-read.rc", src);
    let p = file.path().to_str().expect("UTF-8 path");
    for opt in [&[][..], &["--opt"][..]] {
        let args = [&["run", p, "--store", "1,2"][..], opt].concat();
        let r = recant_tools(&args, &no_tools());
        assert_eq!((r.code, r.out.as_str()), (Exit::Diagnostics, ""), "{opt:?}");
        assert!(r.err.contains("R-CHG-001 parked-access"), "{opt:?}: {r:?}");
    }
}

/// Each pass's optimizers (`optimize`, `optimize_with`, `optimize_checked`)
/// give a module that parks back as it is, not only the pipeline (#319
/// re-review): neither pass models park flags. Each program is one the pass
/// rewrites without its guard: the e-graph drops `a += b ^ b`, the linear
/// pass rewrites the swap and the `+=` after it (one rewrite).
#[test]
fn each_pass_alone_keeps_a_module_that_parks() {
    let read = |src: &str| lower(&recant_syntax::parse(src).expect("parses")).expect("checks");
    let m = read("a b\nprocedure main\n  park b;\n  a += b ^ b;\n  wake b\n");
    assert_eq!(recant_opt::updates::optimize(&m).0, m, "the e-graph pass");
    let all = &mut |_: &_, _: &_| true;
    assert_eq!(recant_opt::updates::optimize_checked(&m, all).0, m);
    assert_eq!(recant_opt::updates::optimize_with(&m, &mut |_, _| {}).0, m);
    let m = read(concat!(
        "a b c d\nprocedure main\n  park d;\n",
        "  a ^= b;\n  b ^= a;\n  a ^= b;\n  c += a;\n  wake d\n"
    ));
    let (kept, log) = recant_opt::pass::optimize(&m);
    assert_eq!((kept, log.len()), (m.clone(), 0), "the linear pass");
    assert_eq!(
        recant_opt::pass::optimize_checked(&m, &mut |_, _| true).0,
        m
    );
    assert_eq!(recant_opt::pass::optimize_with(&m, &mut |_, _| {}).0, m);
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn with_the_solver_every_kept_rewrite_is_proved() {
    let all = examples();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let workers = std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .min(6)
        .min(all.len().max(1));
    std::thread::scope(|s| {
        let hs: Vec<_> = (0..workers)
            .map(|_| {
                let all = &all;
                let next = &next;
                s.spawn(recant_meter::carry(move || {
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(ex) = all.get(i) else {
                            break;
                        };
                        let p = ex.path.to_str().expect("UTF-8 path");
                        let m =
                            lower(&recant_syntax::parse(&ex.src).expect("parses")).expect("checks");
                        let r = recant(&["mir", p, "--opt"]);
                        assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""), "{}", ex.file);
                        // every rewrite the pass keeps proves, so none is refused
                        assert_eq!(r.out, print(&optimize(&m).0), "{}", ex.file);
                    }
                }))
            })
            .collect();
        for h in hs {
            h.join().expect("opt worker");
        }
    });
    let run = recant(&[
        "run",
        &path("linear_layer.rc"),
        "--store",
        "1,2,3,4",
        "--opt",
    ]);
    let want = "[113465480, 269338240, 100673541, 8392192]\n";
    assert_eq!((run.out.as_str(), run.err.as_str()), (want, ""));

    for rel in ["scoped/fir.rc", "../ed2027/runtime_for_loops.rc"] {
        let p = examples_dir().join(rel);
        let src = std::fs::read_to_string(&p).expect("readable");
        let m = lower(&recant_syntax::parse_checked(&src).expect("parses")).expect("checks");
        let r = recant(&["mir", p.to_str().expect("UTF-8"), "--opt"]);
        assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""), "{rel}");
        assert_eq!(r.out, print(&optimize(&m).0), "{rel}");
    }
    let fir = examples_dir().join("scoped/fir.rc");
    let fir_p = fir.to_str().expect("UTF-8");
    let out = Temp::new("fir-opt-z3.s");
    let built = recant(&[
        "build",
        fir_p,
        "--msize",
        "4",
        "--stats",
        "--opt",
        "-o",
        out.path().to_str().expect("UTF-8"),
    ]);
    assert_eq!(
        (built.code, built.err.as_str()),
        (Exit::Ok, ""),
        "{built:?}"
    );
    assert!(built.out.contains("34 instructions"), "{built:?}");
    for (args, code, want) in [
        (
            &[
                "run",
                fir_p,
                "--store",
                "0,0,0 m 1,2,3,4",
                "--budget",
                "3",
                "--opt",
            ][..],
            Exit::Ok,
            "[30, 0, 0, 1, 2, 3, 4]\n",
        ),
        (
            &[
                "run",
                fir_p,
                "--store",
                "30,0,0 m 1,2,3,4",
                "--budget",
                "3",
                "--backward",
                "--opt",
            ][..],
            Exit::Ok,
            "[0, 0, 0, 1, 2, 3, 4]\n",
        ),
        (
            &[
                "run",
                fir_p,
                "--store",
                "0,0,0 m 1,2,3,4",
                "--engine",
                "emu",
                "--opt",
            ][..],
            Exit::Ok,
            "[30, 0, 0, 1, 2, 3, 4]\n",
        ),
        (
            &[
                "run",
                fir_p,
                "--store",
                "30,0,0 m 1,2,3,4",
                "--engine",
                "emu",
                "--backward",
                "--opt",
            ][..],
            Exit::Ok,
            "[0, 0, 0, 1, 2, 3, 4]\n",
        ),
        (
            &[
                "run",
                fir_p,
                "--store",
                "0,0,0 m 1,2",
                "--budget",
                "3",
                "--opt",
            ][..],
            Exit::Stop,
            "stop SMem\n",
        ),
        (
            &[
                "run",
                fir_p,
                "--store",
                "0,0,0 m 1,2",
                "--engine",
                "emu",
                "--backward",
                "--opt",
            ][..],
            Exit::Stop,
            "stop SMem\n",
        ),
        (
            &[
                "run",
                fir_p,
                "--store",
                "0,1,0 m 1,2,3,4",
                "--budget",
                "3",
                "--opt",
            ][..],
            Exit::Stop,
            "stop SAssert\n",
        ),
        (
            &[
                "run",
                fir_p,
                "--store",
                "0,1,0 m 1,2,3,4",
                "--engine",
                "emu",
                "--backward",
                "--opt",
            ][..],
            Exit::Stop,
            "stop SAssert\n",
        ),
    ] {
        let r = recant(args);
        assert_eq!((r.code, r.out.as_str()), (code, want), "{args:?}: {r:?}");
    }
}

/// The first literal of `m`'s `main`, plus one.
pub(crate) fn literal_off_by_one(m: &mut Module) -> bool {
    fn bump(e: &mut Expr) -> bool {
        match e {
            Expr::Lit(k) => {
                *k = k.wrapping_add(1);
                true
            }
            Expr::Bin(_, a, b) => bump(a) || bump(b),
            Expr::Not(a) | Expr::Shift(_, a, _) => bump(a),
            Expr::Wide(_, args) => args.iter_mut().any(bump),
            Expr::Val(_) => false,
        }
    }
    m.main
        .blocks
        .iter_mut()
        .map(Arc::make_mut)
        .flat_map(|b| &mut b.body)
        .any(|i| match i {
            Instr::Update { e, .. } => bump(e),
            _ => false,
        })
}

/// The check `--opt` runs with the solver refuses a rewrite whose
/// certificate does not prove: each candidate of `linear_layer.rc` (the
/// linear pass's) and of `expressions.rc` (the e-graph pass's), with its
/// first constant one off, is refuted, so nothing is kept; the real
/// candidates prove.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn with_the_solver_a_rewrite_that_does_not_prove_is_refused() {
    let z3 = Z3::from_env().unwrap_or_else(|e| panic!("{e}"));
    for file in ["linear_layer.rc", "expressions.rc"] {
        let m = lowered(file);
        let (mut real, mut refused) = (0, 0);
        let (kept, _) = optimize_checked(&m, &mut |before, after| {
            real += usize::from(proves(&z3, before, after).is_ok());
            let mut wrong = after.clone();
            assert!(literal_off_by_one(&mut wrong), "the rewrite has a constant");
            let why = proves(&z3, before, &wrong).expect_err("a wrong constant is refuted");
            refused += usize::from(why.contains("Refuted"));
            false
        });
        assert_eq!(kept, m, "{file}: nothing is kept");
        assert!(
            real > 0 && real == refused,
            "{file}: {real} proved, {refused} refused"
        );
    }
    let fir = lowered("scoped/fir.rc");
    let mut bad_mem = fir.clone();
    let hit = bad_mem
        .main
        .blocks
        .iter_mut()
        .map(Arc::make_mut)
        .flat_map(|b| &mut b.body)
        .find_map(|i| match i {
            Instr::Mem { addr, .. } => Some(addr),
            _ => None,
        })
        .expect("fir memory op");
    *hit = Expr::Bin(BinOp::Xor, Box::new(hit.clone()), Box::new(Expr::Lit(1)));
    let why = proves(&z3, &fir, &bad_mem).expect_err("corrupt memory address refuted");
    assert!(why.contains("Refuted"), "{why}");
}

#[test]
fn fir_and_runtime_for_loops_opt_preserve_runs_stops_and_memory_certs() {
    let fir = examples_dir().join("scoped/fir.rc");
    let fir_p = fir.to_str().expect("UTF-8");
    let no_z3 = no_tools();
    let base_out = Temp::new("fir-noopt.s");
    let opt_out = Temp::new("fir-opt.s");
    let b0 = recant(&[
        "build",
        fir_p,
        "--msize",
        "4",
        "--stats",
        "-o",
        base_out.path().to_str().expect("UTF-8"),
    ]);
    let b1 = recant_tools(
        &[
            "build",
            fir_p,
            "--msize",
            "4",
            "--stats",
            "--opt",
            "-o",
            opt_out.path().to_str().expect("UTF-8"),
        ],
        &no_z3,
    );
    assert_eq!(b0.code, Exit::Ok, "{b0:?}");
    assert_eq!(b1.code, Exit::Ok, "{b1:?}");
    assert!(b0.out.contains("39 instructions"), "{b0:?}");
    assert!(b1.out.contains("34 instructions"), "{b1:?}");

    for (store, extra, code, want) in [
        (
            "0,0,0 m 1,2,3,4",
            &[][..],
            Exit::Ok,
            "[30, 0, 0, 1, 2, 3, 4]\n",
        ),
        (
            "30,0,0 m 1,2,3,4",
            &["--backward"][..],
            Exit::Ok,
            "[0, 0, 0, 1, 2, 3, 4]\n",
        ),
        (
            "5,0,0 m 10,0,0,1",
            &[][..],
            Exit::Ok,
            "[19, 0, 0, 10, 0, 0, 1]\n",
        ),
        (
            "19,0,0 m 10,0,0,1",
            &["--backward"][..],
            Exit::Ok,
            "[5, 0, 0, 10, 0, 0, 1]\n",
        ),
        ("0,0,0 m 1,2", &[][..], Exit::Stop, "stop SMem\n"),
        (
            "0,0,0 m 1,2",
            &["--backward"][..],
            Exit::Stop,
            "stop SMem\n",
        ),
        ("0,1,0 m 1,2,3,4", &[][..], Exit::Stop, "stop SAssert\n"),
        (
            "0,1,0 m 1,2,3,4",
            &["--backward"][..],
            Exit::Stop,
            "stop SAssert\n",
        ),
    ] {
        for eng in [&["--budget", "3"][..], &["--engine", "emu"][..]] {
            let base = [&["run", fir_p, "--store", store][..], extra, eng].concat();
            let opt = [&base[..], &["--opt"]].concat();
            let r0 = recant(&base);
            let r1 = recant_tools(&opt, &no_z3);
            assert_eq!((r0.code, r0.out.as_str()), (code, want), "{base:?}: {r0:?}");
            assert_eq!((r1.code, r1.out.as_str()), (code, want), "{opt:?}: {r1:?}");
        }
    }

    let rfl = examples_dir().join("../ed2027/runtime_for_loops.rc");
    let rfl_src = std::fs::read_to_string(&rfl).expect("readable");
    let rfl_mod = lower(&recant_syntax::parse_checked(&rfl_src).expect("parses")).expect("checks");
    let cert = crate::opt_corpus::certified("runtime_for_loops", &rfl_mod);
    assert!(cert.refused.is_empty(), "{:?}", cert.refused);
    assert!(!cert.kept.is_empty());
    let rfl_p = rfl.to_str().expect("UTF-8");
    let zeros = format!(
        "{} m {}",
        vec!["0"; rfl_mod.vars.len()].join(","),
        ["0"; 8].join(",")
    );
    let mut bad = vec!["0"; rfl_mod.vars.len()];
    bad[9] = "1";
    let bad_assert = format!("{} m {}", bad.join(","), ["0"; 8].join(","));
    let ok_out = format!("{:?}\n", vec![0u32; rfl_mod.vars.len() + 8]);
    for (store, extra, code, want) in [
        (zeros.as_str(), &[][..], Exit::Ok, ok_out.as_str()),
        (
            zeros.as_str(),
            &["--backward"][..],
            Exit::Ok,
            ok_out.as_str(),
        ),
        (bad_assert.as_str(), &[][..], Exit::Stop, "stop SAssert\n"),
    ] {
        for eng in [
            &["--fuel", "4096", "--budget", "4096"][..],
            &["--engine", "emu"][..],
        ] {
            let base = [&["run", rfl_p, "--store", store][..], extra, eng].concat();
            let opt = [&base[..], &["--opt"]].concat();
            let r0 = recant(&base);
            let r1 = recant_tools(&opt, &no_z3);
            assert_eq!((r0.code, r0.out.as_str()), (code, want), "{base:?}: {r0:?}");
            assert_eq!((r1.code, r1.out.as_str()), (code, want), "{opt:?}: {r1:?}");
        }
    }
}
