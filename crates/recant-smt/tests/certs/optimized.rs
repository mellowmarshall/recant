//! The linear-region pass (`recant-opt`, issue #150) on the real
//! programs, without the solver: what it finds and keeps, the operation
//! counts before and after, and the optimized programs against the
//! originals on the R-MIR interpreter and on recant-emu. The certificates
//! are in `rewrite.rs`.

use crate::support::LIMIT;
use crate::support::opt_programs::{
    CANDIDATES, CHANGED_PROGRAMS, KEPT, LINEAR_REGIONS, Real, real_programs,
};
use recant_backend::exec::Outcome as Emu;
use recant_emu::machine::Dir as EmuDir;
use recant_mir::interp::{Stop, run};
use recant_mir::ir::{BinOp, Block, Dir, Expr, Instr, Link, Module, Proc, UpdateOp};
use recant_mir::wf;
use recant_opt::cost;
use recant_opt::gf2::Bits;
use recant_opt::pass::{Place, optimize, optimize_with, regions};
use recant_opt::{pipeline, updates};
use std::sync::Arc;

/// Fuel and budget for the interpreter's runs of the deterministic starts
/// (a run that needs more stops with `SFuel` on both programs alike).
const FUEL: u32 = 64;

/// The table of the pass on every real program: regions found, rewrites
/// kept, R-MIR word operations and PISA-T instructions before and after.
fn check_pass_on(programs: &[Real]) -> (usize, usize, usize, usize) {
    let (mut regions, mut candidates, mut kept, mut changed) = (0, 0, 0, 0);
    let mut sums = [0usize; 4];
    println!("| program | regions | kept | R-MIR ops | PISA-T instructions |");
    println!("|---|---|---|---|---|");
    for p in programs {
        let mut seen = 0;
        let (o, log) = optimize_with(&p.module, &mut |_, _| seen += 1);
        let before = cost::of(&p.module).unwrap_or_else(|| panic!("{}: not well formed", p.name));
        let after =
            cost::of(&o).unwrap_or_else(|| panic!("{}: optimized, not well formed", p.name));
        let k = log.iter().filter(|r| r.accepted).count();
        assert!(
            log.iter()
                .filter(|r| r.accepted)
                .all(|r| r.best.is_some_and(|(_, c)| c.improves(&r.before)))
        );
        assert_eq!(
            k > 0,
            o != p.module,
            "{}: a module changes exactly when a rewrite is kept",
            p.name
        );
        assert!(
            k == 0 || after.improves(&before),
            "{}: {before:?} -> {after:?}",
            p.name
        );
        let (bp, ap) = (
            before.pisa.expect("compiles"),
            after.pisa.expect("compiles"),
        );
        println!(
            "| {} | {} | {k} | {} → {} | {bp} → {ap} |",
            p.name,
            log.len(),
            before.rmir,
            after.rmir
        );
        for (s, v) in sums.iter_mut().zip([before.rmir, after.rmir, bp, ap]) {
            *s += v;
        }
        regions += log.len();
        candidates += seen;
        kept += k;
        changed += usize::from(k > 0);
    }
    println!(
        "| all | {regions} | {kept} | {} → {} | {} → {} |",
        sums[0], sums[1], sums[2], sums[3]
    );
    (regions, candidates, kept, changed)
}

#[test]
#[ignore = "tier2"]
fn tier2_the_pass_on_every_real_program() {
    let _budget = recant_meter_budgets::budget!();
    assert_eq!(
        check_pass_on(&real_programs()),
        (LINEAR_REGIONS, CANDIDATES, KEPT, CHANGED_PROGRAMS)
    );
}

/// Tier 1 representative: linear-region pass on a sample of real programs.
#[test]
fn the_pass_on_real_programs_sample() {
    let (regions, candidates, ..) =
        check_pass_on(&crate::lift_checker_cases::sample_real_programs());
    assert!(regions > 0 && candidates > 0);
}

/// The optimized programs run as the originals: on the interpreter,
/// forward from every start (stops included) and backward from every end,
/// and compiled on recant-emu, forward and back. For the linear-region
/// pass, the e-graph pass (`recant_opt::updates`) and both in the order of
/// `--opt` (`recant_opt::pipeline`).
#[test]
#[ignore = "tier2"]
fn tier2_optimized_programs_run_as_the_originals() {
    let _budget = recant_meter_budgets::budget!();
    let programs = real_programs();
    let items: Vec<(&str, &Real)> = ["linear", "e-graph", "both"]
        .into_iter()
        .flat_map(|pass| programs.iter().map(move |p| (pass, p)))
        .collect();
    recant_smt::cert_par::each(&items, |&(pass, p)| {
        let o = match pass {
            "linear" => optimize(&p.module).0,
            "e-graph" => updates::optimize(&p.module).0,
            _ => pipeline::optimize(&p.module).0,
        };
        runs_as(pass, p, &o);
    });
}

/// Program `p`, optimized by `pass` into `o`, runs as `p`.
fn runs_as(pass: &str, p: &Real, o: &Module) {
    let Real {
        name,
        module,
        starts,
    } = p;
    let name = format!("{name} ({pass})");
    let (a, b) = (
        wf::check(module).expect("checked"),
        wf::check(o).expect("optimized, checked"),
    );
    let p = recant_backend::compile(&b).unwrap_or_else(|e| panic!("{name}: {e}"));
    for st in starts {
        let want = run(&a, Dir::Forward, FUEL, FUEL, st);
        let got = run(&b, Dir::Forward, FUEL, FUEL, st);
        assert_eq!(got, want, "{name} from {st:x?}");
        let emu = p.run(p.load(st, EmuDir::Forward), LIMIT);
        match &want {
            Ok(end) => {
                assert_eq!(
                    emu,
                    Emu::Done(end.clone()),
                    "{name} on recant-emu from {st:x?}"
                );
                assert_eq!(
                    run(&b, Dir::Backward, FUEL, FUEL, end).as_ref(),
                    Ok(st),
                    "{name} back"
                );
                let back = p.run(p.load(end, EmuDir::Backward), LIMIT);
                assert_eq!(back, Emu::Done(st.clone()), "{name} back on recant-emu");
            }
            Err(Stop::Assert) => assert!(matches!(emu, Emu::Assert(_)), "{name}: {emu:?}"),
            Err(_) => {}
        }
    }
}

/// splitmix64 words for the region checks.
fn words(n: usize, seed: u64) -> Vec<u32> {
    crate::support::words(n, seed)
}

/// Every region's map, applied to the bits of its start words, gives what
/// the interpreter gives when it runs the region's instructions alone (a
/// procedure of the region's slots, from its start values to its end
/// values).
#[test]
fn every_region_agrees_with_the_interpreter() {
    let mut checked = 0;
    for p in real_programs() {
        for place in Place::all(&p.module) {
            let proc = place.of(&p.module);
            for r in regions(&p.module, place) {
                let body = proc.blocks[r.block].body[r.start..r.end].to_vec();
                let alone = Module {
                    vars: r.slots.iter().map(|s| p.module.vars[*s].clone()).collect(),
                    procs: Vec::new(),
                    main: Proc {
                        borrowed: Vec::new(),
                        name: "region".to_string(),
                        blocks: vec![Arc::new(Block {
                            head: Link::Ends(r.inputs.clone().into()),
                            body,
                            tail: Link::Ends(r.outputs.clone().into()),
                        })],
                    },
                };
                let c = wf::check(&alone).unwrap_or_else(|e| panic!("{}: {e:?}", p.name));
                let n = r.slots.len();
                for start in words(16 * n, 41).chunks_exact(n) {
                    let mut x = Bits::zero(32 * n);
                    start
                        .iter()
                        .enumerate()
                        .for_each(|(j, w)| x.set_word(j, *w));
                    let mut y = r.map.m.apply(&x);
                    y.xor(&r.map.c);
                    let got: Vec<u32> = (0..n).map(|j| y.word(j)).collect();
                    assert_eq!(
                        Ok(got),
                        run(&c, Dir::Forward, 1, 0, start),
                        "{} {r:?}",
                        p.name
                    );
                }
                checked += 1;
            }
        }
    }
    assert_eq!(checked, LINEAR_REGIONS);
}

/// Does `e` read a value under an operator the linear reading does not
/// take (`+ - * == <` or `!`)?
fn nonlinear(e: &Expr) -> bool {
    let reads = |e: &Expr| {
        let mut any = false;
        e.each_value(&mut |_| any = true);
        any
    };
    match e {
        Expr::Lit(_) | Expr::Val(_) => false,
        Expr::Bin(BinOp::Xor | BinOp::And | BinOp::Or, a, b) => nonlinear(a) || nonlinear(b),
        Expr::Shift(_, a, _) => nonlinear(a),
        _ => reads(e),
    }
}

/// Near misses on the real programs: no region holds a `+=` or `-=`, a
/// call, a rotation by a value, or an operand that reads a value under
/// `+ - * == <` or `!` (the ChaCha additions, the lifter's compares and
/// products, the CRC's byte tests); and the one `|` of the examples whose
/// operands share bits (expressions.rc, `(x & 255) | (y << 4)`) ends a
/// region: that program has none.
#[test]
fn no_region_holds_a_nonlinear_instruction() {
    for p in real_programs() {
        for place in Place::all(&p.module) {
            for r in regions(&p.module, place) {
                for i in &place.of(&p.module).blocks[r.block].body[r.start..r.end] {
                    let bad = match i {
                        Instr::Update {
                            op: UpdateOp::Xor,
                            e,
                            ..
                        } => nonlinear(e),
                        Instr::Update {
                            op: UpdateOp::Rotl | UpdateOp::Rotr,
                            e,
                            ..
                        } => !matches!(e, Expr::Lit(_)),
                        Instr::Update { .. }
                        | Instr::Call { .. }
                        | Instr::Mem { .. }
                        | Instr::Flag { .. } => true,
                        Instr::Swap { .. } => false,
                    };
                    assert!(!bad, "{}: {i:?} in a region", p.name);
                }
            }
        }
        if p.name == "expressions.rc" {
            assert!(regions(&p.module, Place::Main).is_empty(), "{}", p.name);
        }
    }
}
