//! `invert-sim` with park flags and memory (#332): every procedure of the
//! memory examples, its blocks entered with free flags and a free memory,
//! proved; and a near miss, an inverse whose exchange is a read
//! (`x ^= m[e]` for `x <=> m[e]`), refuted. The inverse of `burn` stops at
//! its horizon, which the claim allows (R-HORIZON).

use crate::proofs::prove_all;
use crate::support::{memory_examples, prove, targets, z3};
use recant_mir::invert;
use recant_mir::ir::{Instr, MemOp};
use recant_mir::wf;
use recant_smt::cert::{Certificate, Outcome};
use recant_smt::sim_invert::{self, Mirror};

fn certificates() -> Vec<Certificate> {
    let mut out = Vec::new();
    for ex in memory_examples() {
        let c = wf::check(&ex.module).expect("checked");
        for (name, target) in targets(&c) {
            let what = format!("{} {name}", ex.file);
            out.push(
                sim_invert::invert(&c, target, &what).unwrap_or_else(|e| panic!("{what}: {e}")),
            );
        }
    }
    out
}

/// Every procedure of the memory examples (11) is built twice to the same
/// text, in QF_ABV, and proves.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn every_memory_procedure_invert_sim_proves() {
    let (a, b) = (certificates(), certificates());
    assert_eq!(a.len(), crate::support::MEMORY_PROCEDURES);
    for (x, y) in a.iter().zip(&b) {
        assert_eq!(x.query, y.query, "{}", x.name);
        assert!(x.query.starts_with("(set-logic QF_ABV)"), "{}", x.name);
    }
    assert_eq!(
        prove_all("invert-sim memory", &a, &|_, _| String::new()),
        a.len()
    );
}

/// An inverse of `array_reverse` whose exchanges read (`MXOR`) instead:
/// the memory is not given back.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn an_inverse_without_its_write_back_is_refuted() {
    let ex = memory_examples()
        .into_iter()
        .find(|e| e.file == "array_reverse.rc")
        .expect("the example");
    let p = &ex.module.main;
    let mut q = invert::proc(p);
    for b in &mut q.blocks {
        let b = std::sync::Arc::make_mut(b);
        for i in &mut b.body {
            if let Instr::Mem { op, .. } = i {
                *op = MemOp::Xor;
            }
        }
    }
    let labels = p
        .blocks
        .iter()
        .flat_map(|b| b.head.labels())
        .map(|l| (*l, *l))
        .collect();
    let m = Mirror {
        forward: p,
        inverse: &q,
        labels,
        machine: true,
    };
    let c = sim_invert::mirror(&m, "near: array_reverse, inverse reads").expect("built");
    let o = prove(&z3(), &c).expect("decided").outcome;
    assert!(matches!(o, Outcome::Refuted(_)), "{o:?}");
}
