#![doc = "SMT handling of the extended R-MIR arithmetic operators."]

use recant_mir::{ir::Dir, lower, wf};
use recant_smt::{
    rmir::{self, EncodeError, Target},
    smtlib::{Script, Sort},
};

#[test]
fn encodes_variable_shifts_and_refuses_unmodeled_asserting_division() {
    for (source_op, smt_op) in [
        ("<<", "bvshl"),
        (">>", "bvlshr"),
        (">>$", "bvashr"),
        ("/", ""),
    ] {
        let source = format!("a b out\nprocedure main\n out ^= a {source_op} b");
        let p = recant_syntax::parse(&source).unwrap();
        let m = lower::lower(&p).unwrap();
        let checked = wf::check(&m).unwrap();
        for dir in [Dir::Forward, Dir::Backward] {
            let mut script = Script::new();
            let start = ["a", "b", "out"].map(|v| script.declare(v, Sort::Bv(32)));
            let encoded = rmir::encode(&mut script, &checked, Target::Main, dir, &start);
            if smt_op.is_empty() {
                assert!(
                    matches!(encoded, Err(EncodeError::Unencoded { .. })),
                    "{encoded:?}"
                );
            } else {
                let term = format!("({smt_op} a b)");
                assert!(encoded.unwrap().store[2].contains(&term) || script.text().contains(&term));
            }
        }
    }
}
