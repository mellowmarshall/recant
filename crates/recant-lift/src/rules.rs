//! The lifter's instruction rules, stated once as data (#178): each rule
//! names an LLVM instruction form, the R-MIR expression it computes into
//! its value's fresh ancilla (`crate::ops`, or the restoring division of
//! `crate::divide`), and the preconditions it needs. The lifter's emission
//! reads this table ([`of`], [`rule`]); recant-smt's structural lift check
//! reads it too (`lift_rules`, `lift_struct`): it matches each instruction
//! of its own LLVM reading to a rule here, builds the rule's expression on
//! the instruction's operands, and proves each real instance once against
//! that reading.
//!
//! Flags (`nuw nsw exact disjoint nneg samesign`), `range` attributes and
//! `llvm.abs`'s `is_int_min_poison` only add poison; no rule reads them,
//! and each lemma states its instance with them (the word the rule gives is
//! the reading's bits, poison or not).

use crate::llvm::{Bin, Div, Inst, Intrinsic, Op, Pred};
use crate::ops::{self, Arg};
use crate::walk::{stmt, update};
use recant_syntax::ast::{BinOp, Expr, Stmt, StmtKind, UpdateOp};

/// A precondition a rule's lemma assumes: each is undefined behaviour in
/// LLVM when it fails, and stated by name, never hidden.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pre {
    /// The divisor (operand 1) is not 0.
    DivisorNonzero,
}

/// How a rule computes its value.
#[derive(Clone, Copy, Debug)]
pub enum Form {
    /// One expression at width `w` (operands of width `aw`).
    Expr(fn(w: u32, aw: u32, args: &[Arg]) -> Expr),
    /// A restoring division (`crate::divide`): steps into the scratch
    /// ancillas, the copy of the result, the steps undone.
    Divide(Div),
}

/// One rule.
#[derive(Clone, Copy, Debug)]
pub struct Rule {
    /// Its name: the LLVM opcode, `icmp.<pred>`, or the intrinsic.
    pub name: &'static str,
    /// What it computes.
    pub form: Form,
    /// Its preconditions.
    pub pre: &'static [Pre],
}

const fn ex(name: &'static str, f: fn(u32, u32, &[Arg]) -> Expr) -> Rule {
    Rule {
        name,
        form: Form::Expr(f),
        pre: &[],
    }
}

fn a(args: &[Arg], i: usize) -> Arg {
    args.get(i).cloned().unwrap_or(Arg {
        e: ops::lit(0),
        k: Some(0),
    })
}

fn bin(op: Bin) -> impl Fn(u32, u32, &[Arg]) -> Expr {
    move |w, _, x| ops::binary(op, w, &a(x, 0), &a(x, 1))
}

fn cmp(p: Pred) -> impl Fn(u32, u32, &[Arg]) -> Expr {
    move |_, aw, x| ops::icmp(p, aw, &a(x, 0), &a(x, 1))
}

fn call(f: Intrinsic) -> impl Fn(u32, u32, &[Arg]) -> Expr {
    move |w, _, x| ops::intrinsic(f, w, x)
}

/// The table.
pub const RULES: &[Rule] = &[
    ex("add", |w, aw, x| bin(Bin::Add)(w, aw, x)),
    ex("sub", |w, aw, x| bin(Bin::Sub)(w, aw, x)),
    ex("mul", |w, aw, x| bin(Bin::Mul)(w, aw, x)),
    ex("xor", |w, aw, x| bin(Bin::Xor)(w, aw, x)),
    ex("and", |w, aw, x| bin(Bin::And)(w, aw, x)),
    ex("or", |w, aw, x| bin(Bin::Or)(w, aw, x)),
    ex("shl", |w, aw, x| bin(Bin::Shl)(w, aw, x)),
    ex("lshr", |w, aw, x| bin(Bin::Lshr)(w, aw, x)),
    ex("ashr", |w, aw, x| bin(Bin::Ashr)(w, aw, x)),
    ex("icmp.eq", |w, aw, x| cmp(Pred::Eq)(w, aw, x)),
    ex("icmp.ne", |w, aw, x| cmp(Pred::Ne)(w, aw, x)),
    ex("icmp.ugt", |w, aw, x| cmp(Pred::Ugt)(w, aw, x)),
    ex("icmp.uge", |w, aw, x| cmp(Pred::Uge)(w, aw, x)),
    ex("icmp.ult", |w, aw, x| cmp(Pred::Ult)(w, aw, x)),
    ex("icmp.ule", |w, aw, x| cmp(Pred::Ule)(w, aw, x)),
    ex("icmp.sgt", |w, aw, x| cmp(Pred::Sgt)(w, aw, x)),
    ex("icmp.sge", |w, aw, x| cmp(Pred::Sge)(w, aw, x)),
    ex("icmp.slt", |w, aw, x| cmp(Pred::Slt)(w, aw, x)),
    ex("icmp.sle", |w, aw, x| cmp(Pred::Sle)(w, aw, x)),
    ex("select", |_, _, x| {
        ops::select(a(x, 0).e, a(x, 1).e, a(x, 2).e)
    }),
    ex("zext", |_, _, x| a(x, 0).e),
    ex("freeze", |_, _, x| a(x, 0).e),
    ex("sext", |w, aw, x| ops::sext(a(x, 0).e, aw, w)),
    ex("trunc", |w, _, x| ops::trunc(a(x, 0).e, w)),
    ex("fshl", |w, aw, x| call(Intrinsic::Fshl)(w, aw, x)),
    ex("fshr", |w, aw, x| call(Intrinsic::Fshr)(w, aw, x)),
    ex("umin", |w, aw, x| call(Intrinsic::Umin)(w, aw, x)),
    ex("umax", |w, aw, x| call(Intrinsic::Umax)(w, aw, x)),
    ex("smin", |w, aw, x| call(Intrinsic::Smin)(w, aw, x)),
    ex("smax", |w, aw, x| call(Intrinsic::Smax)(w, aw, x)),
    ex("abs", |w, aw, x| call(Intrinsic::Abs)(w, aw, x)),
    ex("bitreverse", |w, aw, x| {
        call(Intrinsic::Bitreverse)(w, aw, x)
    }),
    Rule {
        name: "udiv",
        form: Form::Divide(Div::Udiv),
        pre: &[Pre::DivisorNonzero],
    },
    Rule {
        name: "urem",
        form: Form::Divide(Div::Urem),
        pre: &[Pre::DivisorNonzero],
    },
];

/// The rule named `name`.
pub fn rule(name: &str) -> Option<&'static Rule> {
    RULES.iter().find(|r| r.name == name)
}

/// The name of the rule the lifter takes for `op`.
pub fn name(op: &Op) -> &'static str {
    match op {
        Op::Bin(b, _, _) => match b {
            Bin::Add => "add",
            Bin::Sub => "sub",
            Bin::Mul => "mul",
            Bin::Xor => "xor",
            Bin::And => "and",
            Bin::Or => "or",
            Bin::Shl => "shl",
            Bin::Lshr => "lshr",
            Bin::Ashr => "ashr",
        },
        Op::Icmp(p, _, _) => match p {
            Pred::Eq => "icmp.eq",
            Pred::Ne => "icmp.ne",
            Pred::Ugt => "icmp.ugt",
            Pred::Uge => "icmp.uge",
            Pred::Ult => "icmp.ult",
            Pred::Ule => "icmp.ule",
            Pred::Sgt => "icmp.sgt",
            Pred::Sge => "icmp.sge",
            Pred::Slt => "icmp.slt",
            Pred::Sle => "icmp.sle",
        },
        Op::Select(..) => "select",
        Op::Zext(_) => "zext",
        Op::Sext(_) => "sext",
        Op::Trunc(_) => "trunc",
        Op::Freeze(_) => "freeze",
        Op::Intrinsic(f, _) => match f {
            Intrinsic::Fshl => "fshl",
            Intrinsic::Fshr => "fshr",
            Intrinsic::Umin => "umin",
            Intrinsic::Umax => "umax",
            Intrinsic::Smin => "smin",
            Intrinsic::Smax => "smax",
            Intrinsic::Abs => "abs",
            Intrinsic::Bitreverse => "bitreverse",
        },
        Op::Div(Div::Udiv, _, _) => "udiv",
        Op::Div(Div::Urem, _, _) => "urem",
    }
}

/// The rule the lifter takes for `inst` (`None` only when [`name`] gives
/// a name the table lacks, which a Tier 1 test refuses).
pub fn of(inst: &Inst) -> Option<&'static Rule> {
    rule(name(&inst.op))
}

/// The mark of an unrolled iteration's start (`crate::unroll`), on its
/// own counter `k`: `from k == 0 do k += 1 loop skip until 1`. From `k`
/// = 0 it ends with `k` = 1 and changes nothing else; it is a loop top,
/// where the lifter states the relation. A control template of the table,
/// proved once (recant-smt's `lift_marks`).
pub fn mark(k: &str) -> Stmt {
    stmt(StmtKind::Loop {
        a: ops::bin(BinOp::Eq, ops::var(k), ops::lit(0)),
        b: vec![update(UpdateOp::Add, k, ops::lit(1))],
        r: Vec::new(),
        c: ops::lit(1),
    })
}

/// The stop past an unrolled loop's last iteration (`Term::Stop`), on
/// `s`: `if 1 then s += 1 else s -= 1 fi 0`. The exit assertion fails, so
/// every run stops there with `SAssert` (and so does its inverse, `if 0
/// ... fi 1`). The arms are not empty: recant-smt's backend-sim refutes a
/// literal exit assertion after empty arms, though the emulator stops
/// there too (#156). A control template of the table, proved once.
pub fn stop(s: &str) -> Stmt {
    stmt(StmtKind::If {
        c: ops::lit(1),
        t: vec![update(UpdateOp::Add, s, ops::lit(1))],
        f: vec![update(UpdateOp::Sub, s, ops::lit(1))],
        d: ops::lit(0),
    })
}
