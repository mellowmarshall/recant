//! `--opt` on its three paths (`recant_cli::certify`, over
//! `recant_opt::pipeline`): without Z3 it rewrites with the sampled check
//! only and warns on stderr; with the
//! pinned Z3 every kept rewrite is proved, and a rewrite whose
//! certificate does not prove is refused. The two solver tests are
//! `#[ignore]` (scripts/smt/setup.sh fetches Z3).

use crate::support::{Temp, examples, examples_dir, no_tools, recant, recant_tools};
use recant_cli::certify::{NO_Z3, proves};
use recant_cli::exit::Exit;
use recant_mir::ir::{Expr, Instr, Module};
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
}
