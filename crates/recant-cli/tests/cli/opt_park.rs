//! `--opt` on modules that park, wake and burn (#1049, #462's first
//! item): the passes (`recant_opt::pipeline`) keep every park flag at
//! every barrier (`pipeline::flags_kept`), and with the solver each kept
//! rewrite is proved by the `rewrite` certificate read with park flags and
//! memory, forward and backward (`recant_smt::rewrite_cert`).
//!
//! The real programs: `scoped/pid_struct.rc` as written (`park gains.ki`
//! across `pid_step`'s output and saturation code), the Stdlib v0 kernels
//! `iir_biquad_q14`, `siphash_round` and `fft8_q15` as Pass 2's idle
//! parking (`recant_opt::park_opt::park_idle`, its default UNCALIBRATED
//! price) parks them, and the memory examples that park and burn
//! (`park_wake.rc`, `call_park.rc`, `burn.rc`). Tier 1: each optimized
//! program passes the park-flag check with the same flags at every
//! barrier, and every run line runs to the same result (or stop) as the
//! program before, forward and backward, on the R-MIR interpreter and on
//! PISA-T; each rewrite's certificates are made both ways. Near misses: a
//! flag instruction ends a linear region, so two equal exclusive-ors on
//! either side of it stay apart. Mutants: an update moved past a `wake`
//! (the park-flag check refuses it), one moved past a `burn`, and a wrong
//! constant in `pid_struct`'s rewrite while `gains.ki` is parked (both
//! change a run). Tier 3 (`opt_park_z3.rs`) proves every certificate in a
//! cold cache and refutes the mutants.

use crate::opt_corpus::{certs, stdlib};
use crate::support::example;
use recant_backend::exec::Outcome as Emu;
use recant_backend::regs::MAX_RESIDENT;
use recant_backend::{Compiled, compile_mem};
use recant_emu::machine::Dir as EmuDir;
use recant_emu::step::DEFAULT_STEPS;
use recant_mir::interp::run;
use recant_mir::ir::{Dir, Expr, FlagOp, Instr, Module, Proc};
use recant_mir::{lower::lower, park, wf};
use recant_opt::park_opt::{ParkPrice, park_idle, park_targets};
use recant_opt::pipeline::{self, flags_kept, optimize};
use recant_smt::cert::{Certificate, Claim};
use std::sync::Arc;

/// One real program that parks: its module, data-memory size and run
/// lines' starts, fuel and budget.
pub(crate) struct Parked {
    pub(crate) name: &'static str,
    pub(crate) module: Module,
    pub(crate) msize: u32,
    pub(crate) runs: Vec<(Vec<u32>, u32, u32)>,
}

/// `memory/FILE` as written.
fn memory(name: &'static str) -> Parked {
    let src = example(&format!("memory/{name}.rc"));
    let module = lowered(&src);
    let runs = recant_ast::runs::runs(&src).expect("run lines");
    let n = module.vars.len();
    Parked {
        name,
        msize: (runs[0].start.len() - n) as u32,
        runs: runs
            .into_iter()
            .map(|r| (r.start, r.fuel, r.budget))
            .collect(),
        module,
    }
}

/// The Stdlib v0 kernel `name`, parked by Pass 2 when `pass2`.
pub(crate) fn kernel(name: &'static str, pass2: bool) -> Parked {
    let k = stdlib(name);
    let module = match pass2 {
        true => park_idle(&k.module, &[], &ParkPrice::default()).0,
        false => k.module,
    };
    let runs = k.runs.into_iter().map(|r| (r.start, r.fuel, r.budget));
    Parked {
        name,
        module,
        msize: k.msize,
        runs: runs.collect(),
    }
}

/// Every real program of the module documentation.
pub(crate) fn real() -> Vec<Parked> {
    let mut out = vec![kernel("pid_struct", false)];
    out.extend(["iir_biquad_q14", "siphash_round", "fft8_q15"].map(|k| kernel(k, true)));
    out.extend(["park_wake", "call_park", "burn"].map(memory));
    out
}

/// What `--opt` does to each real program: e-graph rewrites kept, linear
/// rewrites kept, blocks changed, and of those the ones that hold a flag
/// instruction.
const PINS: [(&str, [usize; 4]); 7] = [
    ("pid_struct", [13, 0, 13, 0]),
    ("iir_biquad_q14", [14, 0, 14, 1]),
    ("siphash_round", [2, 1, 3, 0]),
    ("fft8_q15", [4, 0, 1, 1]),
    ("park_wake", [0, 0, 0, 0]),
    ("call_park", [0, 0, 0, 0]),
    ("burn", [0, 0, 0, 0]),
];

/// Each procedure of `m` with its index (`None`: `main`).
fn procs(m: &Module) -> Vec<(Option<usize>, &Proc)> {
    let table = m.procs.iter().enumerate().map(|(i, p)| (Some(i), p));
    table.chain([(None, &m.main)]).collect()
}

/// The blocks `o` changes of `m` (procedure, block), and how many of them
/// hold a flag instruction.
fn changed(m: &Module, o: &Module) -> (Vec<(Option<usize>, usize)>, usize) {
    let (mut out, mut flagged) = (Vec::new(), 0);
    for ((i, p), (_, q)) in procs(m).into_iter().zip(procs(o)) {
        for (k, (x, y)) in p.blocks.iter().zip(&q.blocks).enumerate() {
            if x != y {
                out.push((i, k));
                let flag = x.body.iter().any(|i| matches!(i, Instr::Flag { .. }));
                flagged += usize::from(flag);
            }
        }
    }
    (out, flagged)
}

/// `m` from `store` in `dir` on the R-MIR interpreter: the end store or
/// the stop's name.
pub(crate) fn mir(m: &Module, dir: Dir, fb: (u32, u32), store: &[u32]) -> Result<Vec<u32>, String> {
    let c = wf::check(m).expect("well formed");
    run(&c, dir, fb.0, fb.1, store).map_err(|s| s.name().to_string())
}

/// `m` compiled for `msize` data words, or why the backend refuses it.
pub(crate) fn compiled(m: &Module, msize: u32) -> Result<Compiled, String> {
    compile_mem(&wf::check(m).expect("well formed"), msize).map_err(|e| e.to_string())
}

/// `b` from `store` in `dir` on PISA-T: the end store or the R-MIR stop
/// its trap stands for.
pub(crate) fn on(b: &Compiled, dir: EmuDir, store: &[u32]) -> Result<Vec<u32>, String> {
    match b.run(b.load(store, dir), DEFAULT_STEPS) {
        Emu::Done(ws) => Ok(ws),
        Emu::Assert(_) => Err("SAssert".to_string()),
        Emu::Trap(t, at) => Err(b
            .core_stop(t, &at)
            .map_or(format!("{t:?}"), |s| s.name().into())),
        other => Err(format!("{other:?}")),
    }
}

/// [`on`] for `m` with no data memory.
fn emu(m: &Module, dir: EmuDir, store: &[u32]) -> Result<Vec<u32>, String> {
    on(&compiled(m, 0).expect("compiles"), dir, store)
}

/// `o` against `m` on every run line of `p`: the same end (or stop)
/// forward on both engines, and from that end the same backward (the
/// start, or `SHorizon` after a burn).
fn runs_equal(p: &Parked, m: &Module, o: &Module) {
    let both = [m, o].map(|x| compiled(x, p.msize));
    let pisa: Vec<&Compiled> = both.iter().filter_map(|b| b.as_ref().ok()).collect();
    assert_eq!(pisa.len(), 2, "{}: {:?}", p.name, both.map(|b| b.err()));
    for (start, fuel, budget) in &p.runs {
        let name = format!("{} {:x?}", p.name, &start[..m.vars.len()]);
        // Pass 2's parks and wakes are steps the run lines' fuel does not
        // count: fuel is a bound, so four times it
        let fb = (fuel.saturating_mul(4), *budget);
        let end = mir(m, Dir::Forward, fb, start);
        assert_eq!(mir(o, Dir::Forward, fb, start), end, "{name}: mir forward");
        for b in &pisa {
            assert_eq!(on(b, EmuDir::Forward, start), end, "{name}: emu forward");
        }
        let Ok(end) = end else { continue };
        let back = mir(m, Dir::Backward, fb, &end);
        assert_eq!(
            mir(o, Dir::Backward, fb, &end),
            back,
            "{name}: mir backward"
        );
        let horizon = Err("SHorizon".to_string());
        assert!(
            back.as_deref() == Ok(start) || back == horizon,
            "{name}: {back:?}"
        );
        for b in &pisa {
            assert_eq!(on(b, EmuDir::Backward, &end), back, "{name}: emu backward");
        }
    }
}

/// The program `src` lowered.
pub(crate) fn lowered(src: &str) -> Module {
    lower(&recant_syntax::parse(src).expect("parses")).expect("checks")
}

#[test]
fn parked_real_programs_keep_their_flags_and_run_equal_both_ways_on_both_engines() {
    let mut got = Vec::new();
    for p in real() {
        let m = &p.module;
        assert!(
            pipeline::has_flags(m) && pipeline::parks_safe(m),
            "{}",
            p.name
        );
        let (o, rep) = optimize(m);
        park::check(&wf::check(&o).expect("well formed")).expect("park-flag check");
        assert!(
            flags_kept(m, &o),
            "{}: the same flags at every barrier",
            p.name
        );
        let e = rep.updates.iter().filter(|u| u.accepted).count();
        let l = rep.regions.iter().filter(|r| r.accepted).count();
        let (blocks, flagged) = changed(m, &o);
        got.push((p.name, [e, l, blocks.len(), flagged]));
        runs_equal(&p, m, &o);
        let cs = certs(m, &o, p.name).expect("made");
        assert_eq!(
            cs.len(),
            2 * blocks.len(),
            "{}: forward and backward",
            p.name
        );
        assert!(
            cs.iter().all(|c| c.query.contains("park_checked")),
            "{}",
            p.name
        );
        let back = cs.iter().filter(|c| c.name.ends_with(" backward")).count();
        assert_eq!(back, blocks.len(), "{}", p.name);
        if p.name == "pid_struct" {
            assert_eq!(
                parked_span(m, &blocks).len(),
                1,
                "one rewrite while ki is parked"
            );
        }
        if p.name == "fft8_q15" {
            assert_eq!(park_targets(m).len(), MAX_RESIDENT);
            assert_eq!(park_targets(&o).len(), MAX_RESIDENT);
            let want = [
                Claim::Backend,
                Claim::BackendBack,
                Claim::BackendSim,
                Claim::BackendBackSim,
            ];
            for (tag, md) in [("fft8_q15 parked", m), ("fft8_q15 parked+opt", &o)] {
                let bcs = backend_certs(tag, md, p.msize);
                let got_claims: Vec<Claim> = bcs.iter().map(|c| c.claim).collect();
                assert_eq!(got_claims, want, "{tag}");
                assert!(
                    bcs.iter()
                        .all(|c| c.query.matches("(check-sat)").count() >= 2)
                );
            }
        }
    }
    println!("pins: {got:?}");
    assert_eq!(got, PINS.to_vec());
}

/// The blocks of `pid_struct`'s `pid_step` among `blocks` that lie between
/// the block that parks `gains.ki` and the one that wakes it (the lowering
/// lays a procedure's blocks out in source order): the procedure's index
/// and each block's.
pub(crate) fn parked_span(m: &Module, blocks: &[(Option<usize>, usize)]) -> Vec<(usize, usize)> {
    let p = m.procs.iter().position(|p| p.name.starts_with("pid_step"));
    let p = p.expect("pid_step");
    let at = |park: bool| {
        m.procs[p].blocks.iter().position(|b| {
            let is = |op: &FlagOp| matches!(op, FlagOp::Park { .. }) == park;
            b.body
                .iter()
                .any(|i| matches!(i, Instr::Flag { op, .. } if is(op)))
        })
    };
    let (Some(lo), Some(hi)) = (at(true), at(false)) else {
        panic!("pid_step parks and wakes");
    };
    blocks
        .iter()
        .filter(|(q, k)| *q == Some(p) && (lo + 1..hi).contains(k))
        .map(|(_, k)| (p, *k))
        .collect()
}

/// Two equal exclusive-ors, with nothing between them (the pass removes
/// both), with a `burn` of their operand between them, and with a `park`
/// and `wake` of another variable between them.
pub(crate) const NEAR: [&str; 3] = [
    "b c d\nprocedure main\n  d ^= c;\n  d ^= c\n",
    "b c d\nprocedure main\n  d ^= c;\n  burn c;\n  d ^= c\n",
    "b c d\nprocedure main\n  d ^= c;\n  park b;\n  wake b;\n  d ^= c\n",
];

/// `NEAR[1..]` with the two exclusive-ors merged (removed) across the
/// flags.
pub(crate) const MERGED: [&str; 2] = [
    "b c d\nprocedure main\n  burn c\n",
    "b c d\nprocedure main\n  park b;\n  wake b\n",
];

#[test]
fn a_flag_ends_a_linear_region_so_equal_xors_across_it_stay_apart() {
    let (o, _) = optimize(&lowered(NEAR[0]));
    assert!(
        o.main.blocks[0].body.is_empty(),
        "with no flag the two cancel"
    );
    for (src, merged) in NEAR[1..].iter().zip(MERGED) {
        let m = lowered(src);
        let (o, rep) = optimize(&m);
        assert_eq!(o, m, "{src}: nothing merged across the flag");
        assert_eq!(
            recant_opt::region::find(&m.main, 3).len(),
            2,
            "{src}: two regions"
        );
        assert!(rep.regions.iter().all(|r| !r.accepted), "{src}");
        // the merge itself: wrong across `burn` (d ends c ^ 0, not d),
        // right across `park b`/`wake b` (the barrier is conservative)
        let g = lowered(merged);
        let (start, fb) = ([5, 7, 0], (8, 8));
        let (a, b) = (
            mir(&m, Dir::Forward, fb, &start),
            mir(&g, Dir::Forward, fb, &start),
        );
        assert_eq!(a != b, merged.contains("burn"), "{src}: {a:?} {b:?}");
        assert_eq!(emu(&g, EmuDir::Forward, &start), b, "{src}: emu");
        assert_eq!(certs(&m, &g, "merge").expect("made").len(), 2, "{src}");
    }
}

/// An update that reads `b` after `wake b`, and the mutant that moves it
/// before the wake; an update before `burn c` that reads `c`, and the
/// mutant that moves it after the burn.
pub(crate) const MOVED: [(&str, &str); 2] = [
    (
        "a b c\nprocedure main\n  park b;\n  c += 1;\n  wake b;\n  a += b\n",
        "a b c\nprocedure main\n  park b;\n  c += 1;\n  a += b;\n  wake b\n",
    ),
    (
        "a b c\nprocedure main\n  a ^= c;\n  burn c\n",
        "a b c\nprocedure main\n  burn c;\n  a ^= c\n",
    ),
];

#[test]
fn an_update_moved_across_a_wake_or_a_burn_is_caught() {
    let (start, fb) = ([1, 2, 3], (8, 8));
    // past the wake: the park-flag check refuses it, the passes do not keep
    // it, no certificate is made, and both engines stop with SParked
    let (m, bad) = (lowered(MOVED[0].0), lowered(MOVED[0].1));
    let faults = park::check(&wf::check(&bad).expect("well formed")).expect_err("a fault");
    assert!(
        faults[0].to_string().contains("parked-access"),
        "{faults:?}"
    );
    assert!(!pipeline::parks_safe(&bad) && !flags_kept(&m, &bad));
    let why = certs(&m, &bad, "moved").expect_err("refused");
    assert!(
        why.contains("park-flag check finds a fault in the rewritten module"),
        "{why}"
    );
    assert_eq!(mir(&m, Dir::Forward, fb, &start), Ok(vec![3, 2, 4]));
    assert_eq!(mir(&bad, Dir::Forward, fb, &start), Err("SParked".into()));
    assert_eq!(emu(&bad, EmuDir::Forward, &start), Err("SParked".into()));
    // past the burn: the flags are kept, but the words change (a ^= 0)
    let (m, bad) = (lowered(MOVED[1].0), lowered(MOVED[1].1));
    assert!(pipeline::parks_safe(&bad) && flags_kept(&m, &bad));
    assert_eq!(mir(&m, Dir::Forward, fb, &start), Ok(vec![2, 2, 0]));
    assert_eq!(mir(&bad, Dir::Forward, fb, &start), Ok(vec![1, 2, 0]));
    assert_eq!(emu(&bad, EmuDir::Forward, &start), Ok(vec![1, 2, 0]));
    assert_eq!(certs(&m, &bad, "moved").expect("made").len(), 2);
}

/// The last literal of `e`, plus one.
fn bump_last(e: &mut Expr) -> bool {
    match e {
        Expr::Lit(k) => {
            *k = k.wrapping_add(1);
            true
        }
        Expr::Bin(_, a, b) => bump_last(b) || bump_last(a),
        Expr::Not(a) | Expr::Shift(_, a, _) => bump_last(a),
        Expr::Wide(_, args) => args.iter_mut().rev().any(bump_last),
        Expr::Val(_) => false,
    }
}

/// `pid_struct`, and its optimized module with the last literal of the
/// rewrite made while `gains.ki` is parked one off (a wrong rewrite of a
/// block entered with a parked value).
pub(crate) fn wrong_in_the_parked_span() -> (Parked, Module) {
    let p = kernel("pid_struct", false);
    let (mut bad, _) = optimize(&p.module);
    let (blocks, _) = changed(&p.module, &bad);
    let [(q, k)] = parked_span(&p.module, &blocks)[..] else {
        panic!("one rewrite in the span");
    };
    let b = Arc::make_mut(&mut bad.procs[q].blocks[k]);
    let bumped = b.body.iter_mut().any(|i| match i {
        Instr::Update { e, .. } => bump_last(e),
        _ => false,
    });
    assert!(bumped, "the rewrite has a literal");
    (p, bad)
}

#[test]
fn a_wrong_constant_while_a_value_is_parked_changes_a_run() {
    let (p, bad) = wrong_in_the_parked_span();
    let m = &p.module;
    let differs = p
        .runs
        .iter()
        .any(|(s, f, b)| mir(m, Dir::Forward, (*f, *b), s) != mir(&bad, Dir::Forward, (*f, *b), s));
    assert!(differs, "a run line changes");
    assert!(flags_kept(m, &bad), "the flags alone do not show it");
    assert_eq!(certs(m, &bad, "wrong").expect("made").len(), 26);
}

pub(crate) fn backend_certs(tag: &str, m: &Module, msize: u32) -> Vec<Certificate> {
    let c = wf::check(m).expect("well formed");
    let b = compiled(m, msize).expect("compiles");
    vec![
        recant_smt::backend_cert::backend(&c, &b, &format!("{tag} backend")).expect("backend"),
        recant_smt::backend_cert::backend_back(&b, &format!("{tag} backend-back"))
            .expect("backend-back"),
        recant_smt::sim_backend::backend(&c, &b, &format!("{tag} backend-sim"))
            .expect("backend-sim"),
        recant_smt::sim_backend::backend_back(&c, &b, &format!("{tag} backend-back-sim"))
            .expect("backend-back-sim"),
    ]
}

#[test]
fn more_than_max_resident_park_targets_is_still_refused_by_backend() {
    let vars = (0..30)
        .map(|i| format!("v{i}"))
        .collect::<Vec<_>>()
        .join(" ");
    let parks = (0..=MAX_RESIDENT)
        .map(|i| format!("park v{i}"))
        .collect::<Vec<_>>()
        .join("; ");
    let wakes = (0..=MAX_RESIDENT)
        .rev()
        .map(|i| format!("wake v{i}"))
        .collect::<Vec<_>>()
        .join("; ");
    let m = lowered(&format!(
        "{vars}\nprocedure main\n  {parks}; v29 += 1; {wakes}"
    ));
    park::check(&wf::check(&m).expect("wf")).expect("park clean");
    assert_eq!(park_targets(&m).len(), MAX_RESIDENT + 1);
    let err = compiled(&m, 0).expect_err("backend must refuse frame park");
    assert!(
        err.contains("park or wake of a variable in the frame"),
        "{err}"
    );
}
