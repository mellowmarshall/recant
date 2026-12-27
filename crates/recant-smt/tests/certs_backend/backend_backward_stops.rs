//! The backward stops by lemma (#433): each word instance's backward stop
//! lemma (`backend_rules::parked_back_lemma`), and the backward form with
//! no words where a span's guard is false.

use crate::backend_memory_effect::parked_instances;
use crate::backend_memory_near::refuted;
use crate::proof_helpers::prove_all;
use recant_backend::rules::{Inst, Meaning, Rule};
use recant_emu::isa::Reg;
use recant_mir::ir::{Expr, UpdateOp, Value};
use recant_smt::backend_rules::{parked_back_lemma, parked_back_lemma_with};
use recant_smt::cert::Certificate;

/// The backward stop lemmas of every memory program's word instances, one
/// for each instance with a backward check line.
fn back_lemmas() -> Vec<Certificate> {
    parked_instances()
        .iter()
        .filter_map(|i| parked_back_lemma(i).expect("built"))
        .collect()
}

/// Each is built, its name ends with ` parked back`. Light: about 0.1 s
/// (no solver).
#[test]
fn every_back_lemma_builds() {
    let all = back_lemmas();
    assert!(!all.is_empty());
    for x in &all {
        assert!(x.name.ends_with(" parked back"), "{}", x.name);
        assert!(x.query.starts_with("(set-logic"), "{}", x.name);
    }
}

/// Every backward stop lemma proves.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn every_back_lemma_proves() {
    let certs = back_lemmas();
    let n = prove_all("parked back rule lemma", &certs, &|_, _| String::new());
    assert_eq!(n, certs.len());
}

/// `not` (`XORI w, 1; SLTUX d, a, w; XORI w, 1`) with its last line made
/// `EXCH w, [w]`, a line that names only the temporary but writes a data
/// word: backward, the `EXCH` runs before the `SLTUX` stops, so the
/// machine at the stop is not the end's. Its backward stop lemma is
/// refuted; the real `not`'s proves (in [`every_back_lemma_proves`] where
/// a program uses it, and here).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_backward_stop_after_a_write_to_memory_is_refuted() {
    let real = recant_backend::rules::rule("not").expect("the table's");
    let wrong = Rule {
        name: "not",
        roles: &["d", "a", "w"],
        meaning: Meaning::Update(UpdateOp::Xor, |_| Expr::Not(Box::new(Expr::Val(Value(0))))),
        code: &["XORI {w}, 1", "SLTUX {d}, {a}, {w}", "EXCH {w}, [{w}]"],
    };
    let i = Inst {
        rule: "not".into(),
        regs: vec![Reg::from_bits(1), Reg::from_bits(2), Reg::from_bits(3)],
        k: 0,
    };
    let good = parked_back_lemma_with(real, &i)
        .expect("built")
        .expect("a check line");
    assert_eq!(
        prove_all("parked back rule lemma", &[good], &|_, _| String::new()),
        1
    );
    let bad = parked_back_lemma_with(&wrong, &i)
        .expect("built")
        .expect("a check line");
    refuted(&bad);
}
