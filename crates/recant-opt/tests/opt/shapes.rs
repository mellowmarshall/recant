//! The e-graph pass keeps what it found per operand shape and operator
//! (`recant_opt::shape`, issue #254): one shape under two operators gets
//! each operator's own choice.

use recant_mir::ir::{BinOp, Block, Expr, Instr, Link, Module, Proc, UpdateOp, Value};
use recant_opt::extract::Choice;
use recant_opt::updates;
use std::sync::Arc;

/// `a ^= 16 + 16` and `b rotl= 16 + 16`: one operand, whose word 32 is
/// cheaper as a literal for `^=` and leaves `b` as it is for `rotl=`, so
/// that update goes.
#[test]
fn one_shape_under_two_operators_gets_each_operators_choice() {
    let e = Expr::Bin(BinOp::Add, Box::new(Expr::Lit(16)), Box::new(Expr::Lit(16)));
    let update = |op, dst, src| Instr::Update {
        op,
        dst: Value(dst),
        src: Value(src),
        e: e.clone(),
    };
    let m = Module {
        vars: vec!["a".to_string(), "b".to_string()],
        procs: Vec::new(),
        main: Proc {
            borrowed: Vec::new(),
            name: "main".to_string(),
            blocks: vec![Arc::new(Block {
                head: Link::Ends(vec![Value(0), Value(1)].into()),
                body: vec![update(UpdateOp::Xor, 2, 0), update(UpdateOp::Rotl, 3, 1)],
                tail: Link::Ends(vec![Value(2), Value(3)].into()),
            })],
        },
    };
    let (_, log) = updates::optimize(&m);
    let choice = |at: usize| {
        let s = log
            .iter()
            .find(|s| s.at == at)
            .expect("the update is logged");
        assert!(s.accepted, "{s:?}");
        s.choice.clone()
    };
    assert_eq!(choice(0), Some(Choice::Operand(Expr::Lit(32))));
    assert_eq!(choice(1), Some(Choice::Drop));
}

/// `a ^= 16 + 16` and `b ^= 16 + 17`: one operand form under one operator,
/// but other literals, so other choices (32 and 33): the kept choice is
/// keyed by the literals too (#254 review: a key without them passed every
/// Tier 1 test).
#[test]
fn one_form_with_other_literals_gets_its_own_choice() {
    let sum = |a, b| Expr::Bin(BinOp::Add, Box::new(Expr::Lit(a)), Box::new(Expr::Lit(b)));
    let update = |e: Expr, dst, src| Instr::Update {
        op: UpdateOp::Xor,
        dst: Value(dst),
        src: Value(src),
        e,
    };
    let m = Module {
        vars: vec!["a".to_string(), "b".to_string()],
        procs: Vec::new(),
        main: Proc {
            borrowed: Vec::new(),
            name: "main".to_string(),
            blocks: vec![Arc::new(Block {
                head: Link::Ends(vec![Value(0), Value(1)].into()),
                body: vec![update(sum(16, 16), 2, 0), update(sum(16, 17), 3, 1)],
                tail: Link::Ends(vec![Value(2), Value(3)].into()),
            })],
        },
    };
    let (_, log) = updates::optimize(&m);
    let choice = |at: usize| {
        let s = log
            .iter()
            .find(|s| s.at == at)
            .expect("the update is logged");
        assert!(s.accepted, "{s:?}");
        s.choice.clone()
    };
    assert_eq!(choice(0), Some(Choice::Operand(Expr::Lit(32))));
    assert_eq!(choice(1), Some(Choice::Operand(Expr::Lit(33))));
}
