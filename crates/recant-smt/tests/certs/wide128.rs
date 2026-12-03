//! The four-word `i128` lane (#964) on its real program, the RV32IM IR of
//! `poly1305::clamp_r`: both readers read it apart, the checker's groups
//! are its three `i128` lines, the near misses are refused by name by
//! both, the certificates are deterministic, and on live Z3 the
//! `lift-wide128` lemmas and the whole-run `lift`, `lift-mem` and
//! `lift-sim` certificates prove while each mutant (of a group, of the
//! scalar program, of the moves through the data memory) is refuted.

#[path = "../../../recant-lift/tests/support/clamp_r_ir.rs"]
mod clamp_r_ir;

use crate::beachhead_12::beachhead_12_ir;
use crate::support::z3;
use clamp_r_ir::MASK;
use recant_lift::Lifted;
use recant_smt::cert::{self, Certificate, Outcome};
use recant_smt::cert_cache::Cache;
use recant_smt::cert_lift::{self, Io};
use recant_smt::llvm_ir::{self, Func};
use recant_smt::llvm_wide128::{self, Group, Op};
use recant_smt::{lift_mem, lift_struct, lift_wide128, sim_lift, solver};
use recant_syntax::ast::{Expr, ExprKind, StmtKind};

fn ir() -> &'static str {
    clamp_r_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

/// The checker's reading, the lifted program and the groups of `clamp_r`.
fn both() -> (Func, Lifted, Vec<Group>) {
    let (ir, sym) = (ir(), clamp_r_ir::symbol(ir()));
    let f = llvm_ir::read(ir, &sym).unwrap_or_else(|e| panic!("checker: {e}"));
    let l = recant_lift::lift(ir, &sym).unwrap_or_else(|e| panic!("lifter: {e}"));
    let g = llvm_wide128::groups(ir, &sym).unwrap_or_else(|e| panic!("groups: {e}"));
    (f, l, g)
}

/// The certificates of `clamp_r`: the group lemmas, `lift-struct` and
/// the whole-run `lift` (each attaching `f.wide`'s lemmas automatically),
/// `lift-mem`, `lift-sim`.
fn certificates(f: &Func, l: &Lifted, g: &[Group]) -> Vec<Certificate> {
    let name = "poly1305::clamp_r";
    let c = l.checked().expect("checked");
    let whole = cert_lift::lift(f, &c, &Io::of(l), name).expect("whole-run lift");
    let mut out = lift_wide128::lemmas(g).expect("lift-wide128");
    out.extend([
        lift_struct::certificate(f, l, name).expect("lift-struct"),
        whole,
        lift_mem::wrapper(f, l, name).expect("lift-mem"),
        sim_lift::lift(f, l, name).expect("lift-sim"),
    ]);
    out
}

#[test]
fn clamp_r_reads_in_both_readers_with_its_three_groups() {
    let (f, l, g) = both();
    assert_eq!(f.rets, vec![32; 4], "four result words");
    assert_eq!(l.outputs.len(), 4);
    assert_eq!(f.wide.len(), g.len(), "Func keeps its wide128 groups");
    let ops: Vec<&Op> = f.wide.iter().map(|g| &g.op).collect();
    assert_eq!(ops, [&Op::Load, &Op::And(MASK), &Op::Store]);
    let c = l.checked().expect("checked");
    let whole = cert_lift::lift(&f, &c, &Io::of(&l), "poly1305::clamp_r").expect("whole");
    let struc = lift_struct::certificate(&f, &l, "poly1305::clamp_r").expect("struct");
    for n in [
        "lift-wide128 load",
        "lift-wide128 and",
        "lift-wide128 store",
    ] {
        assert!(
            whole.lemmas.iter().any(|x| x.name == n),
            "cert_lift::lift attaches {n}"
        );
        assert!(
            struc.lemmas.iter().any(|x| x.name == n),
            "lift_struct::certificate attaches {n}"
        );
    }
    let names: Vec<String> = certificates(&f, &l, &g)
        .iter()
        .map(|c| c.name.clone())
        .collect();
    for n in [
        "lift-wide128 load",
        "lift-wide128 and",
        "lift-wide128 store",
    ] {
        assert!(names.iter().any(|x| x == n), "{n} in {names:?}");
    }
    let (a, b) = (certificates(&f, &l, &g), certificates(&f, &l, &g));
    for (x, y) in a.iter().zip(&b) {
        assert_eq!(
            x.query, y.query,
            "{:?} {} is deterministic",
            x.claim, x.name
        );
    }
}

#[test]
fn clamp_r_near_misses_are_refused_by_name_by_the_checker() {
    let (ir, sym) = (ir(), clamp_r_ir::symbol(ir()));
    for nm in clamp_r_ir::near_misses(ir) {
        let e = llvm_ir::read(&nm.ir, &sym).expect_err(nm.what);
        assert!(e.contains(nm.names), "{}: {e}", nm.what);
        if nm.names != "type `i128`" {
            let e = llvm_wide128::groups(&nm.ir, &sym).expect_err(nm.what);
            assert!(e.contains(nm.names), "{} (groups): {e}", nm.what);
        }
    }
}

/// Decide `c` on live Z3, with a cache of its own (no kept answer).
fn live(c: &Certificate) -> cert::Verdict {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("wide128-cache-{}", std::process::id()));
    let cache = Cache::at(&dir, &solver::pin());
    cert::prove_in(&z3(), &cache, c, solver::ATTEMPT_RLIMIT).expect("the solver runs")
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn clamp_r_certificates_prove_with_z3() {
    let (f, l, g) = both();
    for c in certificates(&f, &l, &g) {
        let v = live(&c);
        println!(
            "poly1305::clamp_r {:?} {}: {:?} in {:.3} s, rlimit {}",
            c.claim, c.name, v.outcome, v.secs, v.rlimit
        );
        assert!(
            matches!(v.outcome, Outcome::Proved),
            "{}: {:?}",
            c.name,
            v.outcome
        );
    }
}

fn refuted(what: &str, c: &Certificate) {
    let v = live(c);
    assert!(
        matches!(v.outcome, Outcome::Refuted(_)),
        "{what}: {:?}",
        v.outcome
    );
}

/// `g` with group `k`'s word `j` changed by `f`.
fn group(g: &[Group], k: usize, j: usize, f: impl Fn(&mut llvm_wide128::Word)) -> Group {
    let mut g = g[k].clone();
    f(&mut g.words[j]);
    g
}

/// `l` with the first literal `from` of its scalar program set to `to`,
/// the R-MIR lowered again: a lifter that wrote it so.
fn literal(l: &Lifted, from: u32, to: u32) -> Lifted {
    fn swap(e: &mut Expr, from: u32, to: u32) -> bool {
        match &mut e.kind {
            ExprKind::Lit(v) if *v == from => {
                *v = to;
                true
            }
            ExprKind::Bin(_, a, b) => swap(a, from, to) || swap(b, from, to),
            ExprKind::Not(a) | ExprKind::Shift(_, a, _) => swap(a, from, to),
            _ => false,
        }
    }
    let mut l = l.clone();
    let body = &mut l.program.procs[0].body;
    let hit = body.iter_mut().any(|s| match &mut s.kind {
        StmtKind::Update { e, .. } => swap(e, from, to),
        _ => false,
    });
    assert!(hit, "a literal {from:#x} in the scalar program");
    l.module = recant_mir::lower::lower(&l.program).expect("lowers");
    l
}

/// The address of move statement `s` through the data memory, if it is one.
fn address(s: &mut recant_syntax::ast::Stmt) -> Option<&mut u32> {
    match &mut s.kind {
        StmtKind::Mem { e, .. } => match &mut e.kind {
            ExprKind::Lit(a) => Some(a),
            _ => None,
        },
        _ => None,
    }
}

/// `l` with the addresses of its first two moves through the data memory
/// exchanged: limb 0 read from limb 1's word and limb 1 from limb 0's.
fn limbs_swapped(l: &Lifted) -> Lifted {
    let mut l = l.clone();
    let w = l.memory.as_mut().expect("`%r`");
    let mut moves: Vec<&mut u32> = w.program.procs[0]
        .body
        .iter_mut()
        .filter_map(address)
        .take(2)
        .collect();
    let [a, b] = &mut moves[..] else {
        panic!("two moves through the data memory");
    };
    std::mem::swap(*a, *b);
    w.module = recant_mir::lower::lower(&w.program).expect("lowers");
    l
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn clamp_r_mutants_are_refuted_with_z3() {
    let (f, l, g) = both();
    // the groups: a dropped clamp bit (word 1's constant keeps bit 32), a
    // wrong limb (word 2 of the `and` reads the operand's word 1), a
    // shifted limb boundary (the load's word 1 a byte late), a wrong limb
    // stored (the store's word 3 is the value's word 2)
    let bad = [
        ("dropped clamp bit", group(&g, 1, 1, |w| w.c |= 1)),
        (
            "wrong operand limb",
            group(&g, 1, 2, |w| w.from = w.from.replace(".w2", ".w1")),
        ),
        ("shifted limb boundary", group(&g, 0, 1, |w| w.off += 1)),
        (
            "wrong stored limb",
            group(&g, 2, 3, |w| w.name = w.name.replace(".w3", ".w2")),
        ),
    ];
    for (what, g) in &bad {
        refuted(what, &lift_wide128::lemma(g).expect("a lemma"));
    }
    // the lifted program: a dropped clamp bit in the scalar program
    // (refuted by `lift-sim` and the whole-run `lift`), and limbs 0 and 1
    // moved from each other's words (refuted by `lift-mem`)
    let dropped = literal(&l, 0x0fff_fffc, 0x0fff_fffd);
    refuted(
        "dropped bit, lift-sim",
        &sim_lift::lift(&f, &dropped, "dropped").expect("built"),
    );
    let c = dropped.checked().expect("checked");
    let whole = cert_lift::lift(&f, &c, &Io::of(&dropped), "dropped").expect("built");
    refuted("dropped bit, lift", &whole);
    let swapped = limbs_swapped(&l);
    match lift_mem::wrapper(&f, &swapped, "swapped") {
        Ok(c) => refuted("swapped limbs, lift-mem", &c),
        Err(e) => println!("swapped limbs: lift-mem refuses: {e}"),
    }
}
