//! Per-block backend simulation certificates (`recant_smt::sim_backend_blocks`,
//! #525): structural equivalence, disjointness, multi-procedure prologue
//! symbol scoping, and live Z3 proof / near-miss refutation.

use crate::algorithms::{UNDECIDED, proved};
use crate::support::{Accepted, accepted, compiled_examples, prove, z3};
use recant_mir::wf::{self, Checked};
use recant_smt::cert::{Certificate, Claim, Outcome};
use recant_smt::cert_par;
use recant_smt::sim_backend::Fallbacks;
use recant_smt::sim_backend_blocks::{BlockCerts, backend_back_blocks, backend_blocks};
use recant_smt::sim_relation::Relation;
use recant_smt::solver::Z3;
use std::collections::HashSet;

const BY_BLOCKS: &[(&str, Claim)] = &[
    ("suite::arith::fix16_div", Claim::BackendSim),
    ("suite::arith::fix16_div", Claim::BackendBackSim),
];

pub(super) fn prove_if_by_blocks(
    z3: &Z3,
    all: &[Accepted],
    x: &Accepted,
    c: &Checked,
    name: &str,
    claim: Claim,
) -> Option<bool> {
    if !BY_BLOCKS
        .iter()
        .any(|(p, k)| *p == x.algo.path && *k == claim)
    {
        return None;
    }
    let bc = match claim {
        Claim::BackendBackSim => backend_back_blocks(c, &x.compiled, name),
        _ => backend_blocks(c, &x.compiled, name),
    }
    .unwrap_or_else(|e| panic!("{name}: {e}"));
    let check_all = |certs: &[Certificate]| {
        cert_par::each(certs, |cert| proved(z3, cert, all))
            .into_iter()
            .all(|ok| ok)
    };
    if !check_all(&bc.lemmas) {
        panic!("{name}: a shared lemma did not prove");
    }
    Some(check_all(&bc.blocks))
}

fn multi_proc_example() -> crate::support::Built {
    compiled_examples()
        .into_iter()
        .find(|b| {
            Relation::of(&b.module, &b.compiled).is_ok_and(|rel| {
                rel.codes.len() >= 2
                    && rel.codes.iter().any(|c| {
                        c.entry.is_some()
                            && (0..c.proc.blocks.len())
                                .filter(|i| !c.threaded.contains(i))
                                .count()
                                >= 2
                    })
            })
        })
        .expect("multi-procedure compiled example")
}

fn assert_blocks_disjoint(bc: &BlockCerts) {
    let mut seen: HashSet<&str> = HashSet::new();
    for b in &bc.blocks {
        for inp in &b.inputs {
            assert!(
                seen.insert(inp.as_str()),
                "input {inp} reused across block certs ({})",
                b.name
            );
        }
    }
}

#[test]
fn fix16_div_blocks_are_disjoint_bounded_and_empty_undecided() {
    assert!(UNDECIDED.is_empty(), "UNDECIDED must stay empty");
    let x = accepted()
        .iter()
        .find(|a| a.algo.path == "suite::arith::fix16_div")
        .expect("fix16_div");
    let c = x.lifted.checked().expect("checked");
    let n = format!("suite {}", x.algo.path);
    for back in [false, true] {
        let bc = match back {
            false => backend_blocks(&c, &x.compiled, &n),
            true => backend_back_blocks(&c, &x.compiled, &n),
        }
        .expect("blocks");
        assert_eq!(bc.lemmas.len(), 348, "back={back}: lemmas");
        assert_eq!(bc.blocks.len(), 835, "back={back}: blocks");
        assert_eq!(bc.fallbacks, Fallbacks::default(), "back={back}: fallbacks");
        assert_blocks_disjoint(&bc);
        for b in &bc.blocks {
            assert!(b.lemmas.is_empty(), "lemmas must not duplicate per block");
            assert!(
                b.query.len() < 100_000,
                "{}: {} bytes exceeds bound",
                b.name,
                b.query.len()
            );
            assert!(
                b.query.contains("stack_bases") && b.query.contains("every_segment_can_run"),
                "{}: missing premises",
                b.name
            );
        }
    }
}

#[test]
fn multi_procedure_blocks_carry_callee_entry_and_facts() {
    let b = multi_proc_example();
    let c = wf::check(&b.module).expect("checked");
    let rel = Relation::of(&b.module, &b.compiled).expect("rel");
    let callee_ci = rel
        .codes
        .iter()
        .position(|code| code.entry.is_some())
        .expect("callee code");
    let base = format!("c{callee_ci}_base");
    let link = format!("c{callee_ci}_link");
    let prefix = format!("{} c{callee_ci}_b", b.name);
    for back in [false, true] {
        let bc = match back {
            false => backend_blocks(&c, &b.compiled, &b.name),
            true => backend_back_blocks(&c, &b.compiled, &b.name),
        }
        .expect("blocks");
        let callee_blocks: Vec<&Certificate> = bc
            .blocks
            .iter()
            .filter(|cert| cert.name.starts_with(&prefix))
            .collect();
        assert!(
            callee_blocks.len() >= 2,
            "{} back={back}: expected >= 2 callee blocks, got {}",
            b.name,
            callee_blocks.len()
        );
        for cert in callee_blocks {
            assert!(
                cert.query.contains(&format!("(declare-const {base} ")),
                "{} back={back}: missing {base}",
                cert.name
            );
            assert!(
                cert.query.contains(&format!("(declare-const {link} ")),
                "{} back={back}: missing {link}",
                cert.name
            );
            assert!(
                cert.query.contains("bvule") && cert.query.contains("bvult"),
                "{} back={back}: missing stack_bases bounds",
                cert.name
            );
        }
    }
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn multi_procedure_blocks_prove_and_mutated_fix16_div_block_is_refuted() {
    let z3 = z3();
    let b = multi_proc_example();
    let c = wf::check(&b.module).expect("checked");
    for back in [false, true] {
        let bc = match back {
            false => backend_blocks(&c, &b.compiled, &b.name),
            true => backend_back_blocks(&c, &b.compiled, &b.name),
        }
        .expect("blocks");
        for cert in bc.lemmas.iter().chain(&bc.blocks) {
            let v = prove(&z3, cert).expect("prove");
            assert_eq!(
                v.outcome,
                Outcome::Proved,
                "{} back={back}: {:?}",
                cert.name,
                v.outcome
            );
        }
    }

    let x = accepted()
        .iter()
        .find(|a| a.algo.path == "suite::arith::fix16_div")
        .expect("fix16_div");
    let fc = x.lifted.checked().expect("checked");
    let fbc = backend_blocks(&fc, &x.compiled, "suite suite::arith::fix16_div").expect("blocks");
    let first = fbc.blocks[0].clone();
    assert_eq!(
        prove(&z3, &first).expect("clean").outcome,
        Outcome::Proved,
        "unmutated block must prove"
    );
    let needle = "(= c0_b0_x0 c0_b0_x0)";
    assert!(
        first.query.contains(needle),
        "expected anchor equality in block 0"
    );
    let mutated = Certificate {
        name: format!("{} mutated", first.name),
        query: first
            .query
            .replacen(needle, "(= c0_b0_x0 (bvadd c0_b0_x0 (_ bv1 32)))", 1),
        ..first
    };
    let res = cert_par::each(&[mutated], |m| prove(&z3, m));
    let v = res.into_iter().next().expect("one").expect("prove");
    assert!(
        matches!(v.outcome, Outcome::Refuted(_)),
        "mutated block must be refuted, got {:?}",
        v.outcome
    );
}
