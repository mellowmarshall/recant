//! The 9-node bitwise pure fold under spill pressure (#779): SHA-256's
//! `Maj`, `((a ^ b) & c) ^ (a & b)`, folds into its `add` consumer with 29
//! inputs (no ancilla), and the folded program passes the structural lift
//! check (Tier 1) and its `lift`, `lift-sim`, and lemma proofs (Z3).

use crate::support::{prove, z3};
use recant_lift::Lifted;
use recant_smt::cert::Outcome;
use recant_smt::cert_lift::{self, Io};
use recant_smt::llvm_ir::{self, Func};
use recant_smt::{lift_struct, sim_lift};

const DL: &str = r#"target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128""#;

/// `%maj` into `%out = add %maj, %d`, with 25 unused padding inputs (29
/// in all, `recant_backend::regs::LAST_FREE`).
fn maj29() -> (Func, Lifted) {
    let p: String = (0..25).map(|k| format!(", i32 noundef %p{k}")).collect();
    let ir = format!(
        "{DL}\ndefine noundef i32 @maj(i32 noundef %a, i32 noundef %b, \
         i32 noundef %c, i32 noundef %d{p}) unnamed_addr {{\nstart:\n  \
         %x = xor i32 %a, %b\n  %t1 = and i32 %x, %c\n  \
         %t2 = and i32 %a, %b\n  %maj = xor i32 %t1, %t2\n  \
         %out = add i32 %maj, %d\n  ret i32 %out\n}}\n"
    );
    let f = llvm_ir::read(&ir, "maj").expect("reads");
    let l = recant_lift::lift(&ir, "maj").expect("lifts");
    assert!(!l.values.contains_key("maj"), "`%maj` folds pure");
    assert_eq!(l.stats.ancillas, 0, "no ancilla for the 9-node `Maj`");
    (f, l)
}

#[test]
fn folded_maj_passes_structural_lift_check() {
    let (f, l) = maj29();
    lift_struct::check(&f, &l).expect("lift-struct accepts the fold");
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn folded_maj_lift_lift_sim_and_lemmas_prove() {
    let z3 = z3();
    let (f, l) = maj29();
    let c = l.checked().expect("checked");
    let mut certs = vec![
        cert_lift::lift(&f, &c, &Io::of(&l), "maj").expect("lift"),
        sim_lift::lift(&f, &l, "maj").expect("lift-sim"),
    ];
    certs.extend(lift_struct::check(&f, &l).expect("lift-struct").lemmas);
    for c in &certs {
        let v = prove(&z3, c).expect("ran z3");
        assert_eq!(v.outcome, Outcome::Proved, "{}: {:?}", c.name, v.outcome);
    }
}
