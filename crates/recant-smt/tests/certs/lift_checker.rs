//! The structural lift check (#178, `lift_struct`, `lift_rules`): it
//! accepts every loop-free lifted function of the suite, the kernels and
//! the gaps fixture with no solver; it refuses near misses (a wrong rule
//! cited, wrong operands, a wrong precondition, the halves out of order);
//! and, with Z3, the rule lemmas prove and wrong rules are refuted.

use crate::lift_checker_cases::{checked, rebuild, renamed};
use crate::proofs::prove_all;
use crate::support::{accepted, demangled, ir, lifted};
use recant_lift::Lifted;
use recant_lift::rules::{Form, RULES, Rule, rule};
use recant_smt::cert::{self, Outcome};
use recant_smt::lift_cfg::inv;
use recant_smt::lift_rules::{self, matched_in};
use recant_smt::lift_struct::check;
use recant_smt::llvm_ir::{self, Func};
use recant_syntax::ast::{Expr, ExprKind, StmtKind, UpdateOp};

/// A hand-written loop-free function (rustc's form) for what the real
/// fixtures lack in loop-free code: phis of the constants 0 and 1 (the
/// lifter copies no 0), `icmp sge`, and a `udiv` by a run-time divisor.
const PHIS: &str = r#"target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
define noundef i8 @phis(i8 noundef %a, i8 noundef %b) unnamed_addr {
start:
  %c = icmp sge i8 %a, %b
  br i1 %c, label %yes, label %no

yes:
  %q = udiv i8 %a, %b
  br label %join

no:
  br label %join

join:
  %p = phi i8 [ 1, %yes ], [ 0, %no ]
  %s = phi i8 [ %q, %yes ], [ 0, %no ]
  %r = add i8 %p, %s
  ret i8 %r
}
"#;

/// [`PHIS`], lifted and read.
pub(crate) fn phis() -> (String, Func, Lifted) {
    let l = recant_lift::lift(PHIS, "phis").unwrap_or_else(|e| panic!("{e}"));
    let f = llvm_ir::read(PHIS, "phis").unwrap_or_else(|e| panic!("{e}"));
    ("phis".into(), f, l)
}

/// Every loop-free lifted function of the three fixtures, read, and
/// [`PHIS`].
pub(crate) fn loop_free() -> Vec<(String, Func, Lifted)> {
    let mut out = vec![phis()];
    for x in accepted() {
        if x.lifted.headers.is_empty() && x.lifted.unrolled.is_empty() {
            out.push((
                format!("suite {}", x.algo.path),
                x.func.clone(),
                x.lifted.clone(),
            ));
        }
    }
    let smt_gated = llvm_ir::gate(ir::ir_host()).expect("gate");
    for (sym, l) in lifted() {
        if l.headers.is_empty() && l.unrolled.is_empty() {
            let f = llvm_ir::read_gated(&smt_gated, &sym).expect("read");
            out.push((format!("lifted {}", demangled(&sym)), f, l));
        }
    }
    out
}

#[test]
#[ignore = "tier2"]
fn tier2_every_loop_free_lifted_function_passes_the_structural_check() {
    let _budget = recant_meter_budgets::budget!();
    let all = loop_free();
    assert!(all.len() >= 30, "{} loop-free functions", all.len());
    crate::lift_checker_cases::check_loop_free_structural(&all);
}

#[test]
fn every_rule_the_lifter_names_is_in_the_table() {
    for r in RULES {
        assert_eq!(rule(r.name).map(|x| x.name), Some(r.name));
    }
    let names: std::collections::BTreeSet<&str> = RULES.iter().map(|r| r.name).collect();
    assert_eq!(names.len(), RULES.len(), "one rule per name");
}

/// [`refuse_with`] on the functions `all`, where `change` may change the
/// reading of the function too.
pub(super) fn refuse_in(
    all: &[(String, Func, Lifted)],
    what: &str,
    why: &str,
    change: &dyn Fn(&mut Func, &mut Lifted) -> bool,
) {
    let mut tried = 0;
    for (n, f, l) in all {
        let (mut f, mut bad) = (f.clone(), l.clone());
        if !change(&mut f, &mut bad) {
            continue;
        }
        tried += 1;
        bad.module = recant_mir::lower::lower(&bad.program).expect("lowers");
        match check(&f, &bad) {
            Ok(_) => panic!("{what}: {n} accepted"),
            Err(e) => assert!(e.contains(why), "{what}: {n}: {e}"),
        }
    }
    assert!(tried > 0, "{what}: no function to change");
}

#[test]
#[ignore = "tier2"]
fn tier2_near_misses_of_the_lift_are_refused() {
    let _budget = recant_meter_budgets::budget!();
    crate::lift_checker_cases::check_lift_near_misses(&crate::lift_checker::loop_free);
}

/// Hand-written functions in rustc's form for the join rules of the
/// straight-line updates in place (#258, `lift_struct_update::merged`):
/// a branch whose `yes` arm computes from its condition (`%n`), and one
/// whose `yes` arm adds into a value (`%s`) whose operand `%a` is read
/// after the join. The lifter keeps both in the Bennett form (`%c` is read
/// by `start`'s branch terminator so it does not die in `yes`, and `%a` is
/// read after the join); the near misses below make them updates in place.
const JOINS: &str = r#"target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
define noundef i32 @cond_arm(i32 noundef %a, i32 noundef %b) unnamed_addr {
start:
  %c = icmp ult i32 %a, %b
  br i1 %c, label %yes, label %no

yes:
  %n = xor i1 %c, true
  %z1 = zext i1 %n to i32
  %z2 = zext i1 %n to i32
  %z = add i32 %z1, %z2
  br label %join

no:
  br label %join

join:
  %p = phi i32 [ %z, %yes ], [ 7, %no ]
  ret i32 %p
}

define noundef i32 @arms(i32 noundef %a, i32 noundef %b) unnamed_addr {
start:
  %c = icmp ult i32 %a, %b
  br i1 %c, label %yes, label %no

yes:
  %s = add i32 %a, %b
  br label %join

no:
  br label %join

join:
  %p = phi i32 [ %s, %yes ], [ 0, %no ]
  %r = xor i32 %p, %a
  ret i32 %r
}
"#;

/// [`JOINS`]'s function `name`, lifted and read.
fn join_fixture(name: &str) -> Vec<(String, Func, Lifted)> {
    let l = recant_lift::lift(JOINS, name).unwrap_or_else(|e| panic!("{e}"));
    let f = llvm_ir::read(JOINS, name).unwrap_or_else(|e| panic!("{e}"));
    check(&f, &l).unwrap_or_else(|e| panic!("{name} as lifted: {e}"));
    vec![(name.into(), f, l)]
}

/// In the `yes` arm of the first top-level `if` of `l`'s compute half: the
/// write of value `v`'s ancilla made the update `x op= e`, the arm's later
/// reads of that ancilla renamed to `x`, `v`'s variable made `x`, and the
/// uncompute half rebuilt.
fn in_place_in_arm(l: &mut Lifted, v: &str, (op, x, e): (UpdateOp, &str, Expr)) -> bool {
    let Some(t) = l.values.get(v).cloned() else {
        return false;
    };
    let n = l.program.procs[0].body.len() / 2;
    let Some(arm) = l.program.procs[0].body[..n]
        .iter_mut()
        .find_map(|s| match &mut s.kind {
            StmtKind::If { t, .. } => Some(t),
            _ => None,
        })
    else {
        return false;
    };
    let Some(i) = arm
        .iter()
        .position(|s| matches!(&s.kind, StmtKind::Update { x, .. } if x.text == t))
    else {
        return false;
    };
    arm[i] = recant_lift::walk::update(op, x, e);
    renamed(&mut arm[i + 1..], &t, x);
    l.values.insert(v.into(), x.into());
    rebuild(l);
    true
}

#[test]
fn near_misses_of_joins_after_updates_in_place_are_refused() {
    // (a) an arm updates the variable its branch's condition reads via narrow
    // `xor i1 %c, true` as `t_c ^= 1` (#682): passes the width pass and
    // `straight`, then `lift_struct_update::merged` refuses it directly.
    refuse_in(
        &join_fixture("cond_arm"),
        "an arm updates the condition (narrow xor)",
        "an arm updates",
        &|_, l| {
            let Some(c) = l.values.get("c").cloned() else {
                return false;
            };
            in_place_in_arm(l, "n", (UpdateOp::Xor, &c, recant_lift::ops::lit(1)))
        },
    );
    // (a') changing `%n`'s width to 32 is refused first by the width pass
    // (`lift_struct_widths`, #572).
    refuse_in(
        &join_fixture("cond_arm"),
        "an arm updates the condition (widened)",
        "`%c` has width 1, used at width 32 (an operand)",
        &|f, l| {
            let Some(c) = l.values.get("c").cloned() else {
                return false;
            };
            for i in f.blocks.iter_mut().flat_map(|b| b.insts.iter_mut()) {
                if i.name.as_deref() == Some("n") {
                    i.width = 32;
                }
            }
            in_place_in_arm(l, "n", (UpdateOp::Xor, &c, recant_lift::ops::lit(1)))
        },
    );
    // (b) the `yes` arm updates `%a`'s variable (`in0_a += in1_b` for `%s`),
    // the `no` arm does not, and `%a` is read after the join: the variable
    // holds `%s` or `%a` there, so it holds no value one can read
    refuse_in(
        &join_fixture("arms"),
        "a pre-branch value read after one arm updated it",
        "was updated",
        &|_, l| {
            let n = l.inputs.len();
            let vars: Vec<String> = l.program.vars[..n].iter().map(|v| v.text.clone()).collect();
            in_place_in_arm(
                l,
                "s",
                (UpdateOp::Add, &vars[0], recant_lift::ops::var(&vars[1])),
            )
        },
    );
}

#[test]
#[ignore = "tier2"]
fn tier2_a_rule_with_the_wrong_precondition_is_refused() {
    let _budget = recant_meter_budgets::budget!();
    crate::lift_checker_cases::check_wrong_precondition(&loop_free());
}

/// With Z3: every lemma of the loop-free functions proves.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn every_lift_rule_lemma_proves() {
    let found = checked(&loop_free());
    let mut certs: Vec<_> = found.into_iter().flat_map(|f| f.lemmas).collect();
    certs.sort_by(|a, b| a.query.cmp(&b.query));
    certs.dedup_by(|a, b| a.query == b.query);
    let t = std::time::Instant::now();
    let n = prove_all("lift-rule", &certs, &|_, _| String::new());
    println!(
        "lift-rule: {n} lemmas proved in {:.1} s",
        t.elapsed().as_secs_f64()
    );
    assert_eq!(n, certs.len());
}

/// With Z3: a wrong rule's lemma is refuted (`uge` as `ugt`, `ashr` as
/// `lshr`, `udiv` without its precondition).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn wrong_rules_are_refuted() {
    let all = loop_free();
    let z3 = crate::support::z3();
    let insts: Vec<&llvm_ir::Ins> = all
        .iter()
        .flat_map(|(_, f, _)| f.blocks.iter().flat_map(|b| b.insts.iter()))
        .collect();
    let swaps: [(&str, &str); 3] = [
        ("icmp.uge", "icmp.ugt"),
        ("ashr", "lshr"),
        ("icmp.sge", "icmp.sgt"),
    ];
    let mut refuted = 0;
    for (real, wrong) in swaps {
        let Some(i) = insts
            .iter()
            .find(|i| lift_rules::matched(i).is_ok_and(|m| m.rule.name == real))
        else {
            continue;
        };
        let w = rule(wrong).expect("rule");
        let table = |n: &str| if n == real { Some(w) } else { rule(n) };
        // the wrong rule's form with the real rule's name and preconditions
        let m = matched_in(&table, i).expect("matched");
        let c = lift_rules::lemma(i, &m).expect("built");
        let v = cert::prove(&z3, &c).expect("ran");
        assert!(
            matches!(v.outcome, Outcome::Refuted(_)),
            "{real} as {wrong}: {:?}",
            v.outcome
        );
        refuted += 1;
    }
    assert_eq!(refuted, 3, "every wrong rule tried");
}

/// With Z3: every entry of the structural check's in-place table (#258,
/// `lift_struct_update::steps`) proves its update lemma on a 32-bit
/// instruction of each rule of the real programs, and a wrong entry gives
/// a refuted one, so a table that accepted it could not make a proved
/// certificate: `and` as `x ^= e`, `add` as `x -= e`, `sub` of its second
/// operand as `x -= e` (that is `e - x`), `fshl(u, u, n)` as `rotr=`.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn wrong_in_place_steps_are_refuted() {
    use lift_rules::Step;
    let all = loop_free();
    let z3 = crate::support::z3();
    let insts: Vec<&llvm_ir::Ins> = all
        .iter()
        .flat_map(|(_, f, _)| f.blocks.iter().flat_map(|b| b.insts.iter()))
        .filter(|i| i.width == 32)
        .collect();
    let step = |op, u, e| Step { op, u, e };
    let cases = [
        ("and", step(UpdateOp::Xor, 0, 1), None),
        (
            "add",
            step(UpdateOp::Sub, 0, 1),
            Some(step(UpdateOp::Add, 0, 1)),
        ),
        (
            "sub",
            step(UpdateOp::Sub, 1, 0),
            Some(step(UpdateOp::Sub, 0, 1)),
        ),
        (
            "fshl",
            step(UpdateOp::Rotr, 0, 2),
            Some(step(UpdateOp::Rotl, 0, 2)),
        ),
    ];
    // the table's own entries, on the first 32-bit instruction of each rule
    let mut first: std::collections::BTreeMap<&str, (&llvm_ir::Ins, lift_rules::Matched)> =
        std::collections::BTreeMap::new();
    for i in &insts {
        if let Ok(m) = lift_rules::matched(i) {
            first.entry(m.rule.name).or_insert((*i, m));
        }
    }
    let mut table = 0;
    for (rule, (i, m)) in &first {
        for t in recant_smt::lift_struct_update::steps(m) {
            let c = lift_rules::update_lemma(i, m, t).expect("built");
            let v = cert::prove(&z3, &c).expect("ran");
            assert_eq!(v.outcome, Outcome::Proved, "the table's {rule} as {t:?}");
            table += 1;
        }
    }
    assert!(table >= 4, "{table} table entries proved");
    for (rule, wrong, right) in cases {
        let (i, m) = insts
            .iter()
            .filter_map(|i| lift_rules::matched(i).ok().map(|m| (*i, m)))
            .find(|(_, m)| match rule {
                "fshl" => m.rule.name == rule && m.args[0].0 == m.args[1].0,
                _ => {
                    m.rule.name == rule
                        && m.args
                            .iter()
                            .all(|(a, _)| matches!(a, llvm_ir::Arg::Local(_)))
                }
            })
            .unwrap_or_else(|| panic!("no 32-bit {rule} to try"));
        let c = lift_rules::update_lemma(i, &m, wrong).expect("built");
        let v = cert::prove(&z3, &c).expect("ran");
        assert!(
            matches!(v.outcome, Outcome::Refuted(_)),
            "{rule} as {wrong:?}: {:?}",
            v.outcome
        );
        if let Some(right) = right {
            let c = lift_rules::update_lemma(i, &m, right).expect("built");
            let v = cert::prove(&z3, &c).expect("ran");
            assert_eq!(v.outcome, Outcome::Proved, "{rule} as {right:?}");
        }
    }
}

/// `llvm.scmp` with its operands swapped: the sign of every nonzero
/// answer flipped (a near miss of the #212 rule).
static SCMP_SWAPPED: Rule = Rule {
    name: "scmp",
    form: Form::Expr(|w, _, x| {
        let swapped = [x[1].clone(), x[0].clone()];
        recant_lift::ops::intrinsic(recant_lift::llvm::Intrinsic::Scmp, w, &swapped)
    }),
    pre: &[],
};

/// `llvm.ctpop` built at width `w - 1` (a near miss of the #212 rule):
/// on a 32-bit word its shift count reaches bit `w - 1` too, which it
/// counts twice (refuted at `0xd0000000`).
static CTPOP_SHORT: Rule = Rule {
    name: "ctpop",
    form: Form::Expr(|w, _, x| {
        let ctpop = recant_lift::llvm::Intrinsic::Ctpop;
        recant_lift::ops::intrinsic(ctpop, w - 1, x)
    }),
    pre: &[],
};

/// With Z3 (#212): the `llvm.scmp` and `llvm.ctpop` lemmas of the suite's
/// real instances (`sign_bth`, `cmp3`, `is_pow2`) are refuted for a rule
/// with the operands swapped (the wrong sign) and for a count built at
/// one bit less; each real rule's lemma is proved.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn wrong_scmp_and_ctpop_rules_are_refuted() {
    let all = loop_free();
    let z3 = crate::support::z3();
    let insts: Vec<&llvm_ir::Ins> = all
        .iter()
        .flat_map(|(_, f, _)| f.blocks.iter().flat_map(|b| b.insts.iter()))
        .collect();
    for wrong in [&SCMP_SWAPPED, &CTPOP_SHORT] {
        let real: Vec<&&llvm_ir::Ins> = insts
            .iter()
            .filter(|i| lift_rules::matched(i).is_ok_and(|m| m.rule.name == wrong.name))
            .collect();
        assert!(!real.is_empty(), "{}: a real instance", wrong.name);
        for i in real {
            let m = lift_rules::matched(i).expect("matched");
            let c = lift_rules::lemma(i, &m).expect("built");
            let v = cert::prove(&z3, &c).expect("ran");
            assert_eq!(v.outcome, Outcome::Proved, "{}", wrong.name);
            let table = |n: &str| {
                if n == wrong.name {
                    Some(wrong)
                } else {
                    rule(n)
                }
            };
            let m = matched_in(&table, i).expect("matched");
            let c = lift_rules::lemma(i, &m).expect("built");
            let v = cert::prove(&z3, &c).expect("ran");
            assert!(
                matches!(v.outcome, Outcome::Refuted(_)),
                "{} wrong: {:?}",
                wrong.name,
                v.outcome
            );
        }
    }
}

/// With Z3: the `udiv` lemmas (the division chain's, `lift_div`) prove
/// with `DivisorNonzero`, and not all of them without it: the Euclid
/// reading says nothing at a divisor 0 (LLVM's undefined behaviour, so
/// the precondition is needed and stated by name). `udiv` in `urem`'s
/// form is refuted under it.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn the_division_lemmas_need_their_precondition() {
    let (_, f, _) = phis();
    let i = f
        .blocks
        .iter()
        .flat_map(|b| b.insts.iter())
        .find(|i| matches!(&i.kind, llvm_ir::Kind::Bin { op, .. } if op == "udiv"))
        .expect("a udiv");
    let z3 = crate::support::z3();
    let outcomes = |m: &lift_rules::Matched| -> Vec<Outcome> {
        let cs = lift_rules::lemmas(i, m).expect("built");
        cs.iter()
            .map(|c| cert::prove(&z3, c).expect("ran").outcome)
            .collect()
    };
    let m = lift_rules::matched(i).expect("matched");
    assert!(
        outcomes(&m).iter().all(|o| *o == Outcome::Proved),
        "with its precondition"
    );
    static NO_PRE: Rule = Rule {
        name: "udiv",
        form: Form::Divide(recant_lift::llvm::Div::Udiv),
        pre: &[],
    };
    let bare = lift_rules::Matched {
        rule: &NO_PRE,
        ..m.clone()
    };
    assert!(
        outcomes(&bare).iter().any(|o| *o != Outcome::Proved),
        "without it"
    );
    let urem = rule("urem").expect("rule");
    let table = |n: &str| if n == "udiv" { Some(urem) } else { rule(n) };
    let wrong = matched_in(&table, i).expect("matched");
    assert!(
        outcomes(&wrong)
            .iter()
            .any(|o| matches!(o, Outcome::Refuted(_))),
        "udiv as urem"
    );
}

#[test]
fn copies_of_constant_phi_inputs_are_checked() {
    let (_, f, l) = phis();
    check(&f, &l).unwrap_or_else(|e| panic!("phis: {e}"));
    let edit = |change: &dyn Fn(&mut Vec<recant_syntax::ast::Stmt>, &str)| {
        let mut bad = l.clone();
        let p = l.values["p"].clone();
        let body = &mut bad.program.procs[0].body;
        let n = body.len() / 2;
        let mut c: Vec<_> = body[..n].to_vec();
        for s in c.iter_mut() {
            if let StmtKind::If { t, f, .. } = &mut s.kind {
                change(t, &p);
                change(f, &p);
            }
        }
        let out = body[n].clone();
        *body = c.clone();
        body.push(out);
        body.extend(inv(&c).expect("no burn"));
        bad.module = recant_mir::lower::lower(&bad.program).expect("lowers");
        check(&f, &bad).map(|_| ())
    };
    let one = |e: &Expr, k: u32| matches!(e.kind, ExprKind::Lit(v) if v == k);
    let dropped = edit(&|arm, p| {
        arm.retain(
            |s| !matches!(&s.kind, StmtKind::Update { x, e, .. } if x.text == p && one(e, 1)),
        )
    });
    assert!(dropped.is_err(), "the copy of 1 dropped: accepted");
    let added = edit(&|arm, p| {
        if !arm
            .iter()
            .any(|s| matches!(&s.kind, StmtKind::Update { x, .. } if x.text == p))
        {
            arm.push(recant_lift::walk::update(
                recant_syntax::ast::UpdateOp::Xor,
                p,
                recant_lift::ops::lit(0),
            ));
        }
    });
    assert!(added.is_err(), "a copy of 0 added: accepted");
}

/// Every statement of `body`, the arms of `if`s included, in order.
fn each(body: &mut [recant_syntax::ast::Stmt], f: &mut dyn FnMut(&mut recant_syntax::ast::Stmt)) {
    for st in body.iter_mut() {
        f(st);
        if let StmtKind::If { t, f: e, .. } = &mut st.kind {
            each(t, f);
            each(e, f);
        }
    }
}

/// [`PHIS`] with its compute half changed by `change` (and its uncompute
/// half the change inverted, the module lowered again): the check's
/// verdict.
fn phis_changed(
    change: &mut dyn FnMut(&mut recant_syntax::ast::Stmt, &Lifted),
) -> Result<(), String> {
    let (_, f, l) = phis();
    let mut bad = l.clone();
    let body = &mut bad.program.procs[0].body;
    let n = body.len() / 2;
    let mut c: Vec<_> = body[..n].to_vec();
    each(&mut c, &mut |st| change(st, &l));
    assert_ne!(c[..], body[..n], "the change changed nothing");
    let out = body[n].clone();
    *body = c.clone();
    body.push(out);
    body.extend(inv(&c).expect("no burn"));
    bad.module = recant_mir::lower::lower(&bad.program).expect("lowers");
    check(&f, &bad).map(|_| ())
}

/// The review's near misses (#178): a phi copy of another value, an `if`
/// whose exit assertion is not its condition, a division whose scratch
/// ancillas alias a value's ancilla (an operand's alias, or the two
/// scratch words' alias, is refused by the lowering already: a
/// self-update).
#[test]
fn near_misses_of_copies_assertions_and_scratch_are_refused() {
    let is_p = |st: &recant_syntax::ast::Stmt, l: &Lifted, k: u32| {
        matches!(&st.kind, StmtKind::Update { x, e, .. }
            if x.text == l.values["p"] && matches!(e.kind, ExprKind::Lit(v) if v == k))
    };
    let set = |st: &mut recant_syntax::ast::Stmt, to: Expr| {
        if let StmtKind::Update { e, .. } = &mut st.kind {
            *e = to;
        }
    };
    let two = phis_changed(&mut |st, l| {
        if is_p(st, l, 1) {
            set(st, recant_lift::ops::lit(2));
        }
    });
    assert!(two.is_err(), "the phi copy of 1 as 2: accepted");
    let a = phis_changed(&mut |st, l| {
        if is_p(st, l, 1) {
            set(st, recant_lift::ops::var(&l.program.vars[0].text));
        }
    });
    assert!(a.is_err(), "the phi copy of 1 as %a: accepted");
    let fi = phis_changed(&mut |st, _| {
        if let StmtKind::If { d, .. } = &mut st.kind {
            *d = recant_lift::ops::lit(1);
        }
    });
    assert!(fi.is_err(), "`fi 1` for `fi c`: accepted");
    // the division's steps: their targets in order
    let (_, _, l) = phis();
    let mut steps = Vec::new();
    each(&mut l.program.procs[0].body.clone(), &mut |st| {
        if let StmtKind::Update { x, .. } = &st.kind
            && x.text.contains("div")
            && !steps.contains(&x.text)
        {
            steps.push(x.text.clone());
        }
    });
    // the remainder's and the quotient's (#366): one on the other is a
    // self-update, refused by the lowering already
    assert_eq!(steps.len(), 2, "{steps:?}");
    for (what, from, to) in [
        (
            "the remainder on a value's ancilla",
            steps[0].clone(),
            l.values["c"].clone(),
        ),
        (
            "the quotient on a value's ancilla",
            steps[1].clone(),
            l.values["c"].clone(),
        ),
    ] {
        // renamed everywhere (writes and reads), so the steps still match
        // their template: only the distinctness check can refuse it
        let r = phis_changed(&mut |st, _| {
            if let StmtKind::Update { x, e, .. } = &mut st.kind {
                if x.text == from {
                    x.text = to.clone();
                }
                *e = lift_rules::subst(e, &|n| (n == from).then(|| recant_lift::ops::var(&to)));
            }
        });
        assert!(r.is_err(), "{what}: accepted");
    }
}

/// Hand-written functions for narrow (`width < 32`) straight-line in-place
/// `xor` (#682): multi-use `i8` and `i1` `xor` (with a local and a masked
/// negative constant `-1` / `true`) update their dead operand in place, while
/// `add i8` and `sub i8` stay Bennett and are refused if mutated in place.
const NARROW_IN_PLACE: &str = r#"target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
define noundef i32 @narrow_xor_local(i8 noundef %a, i8 noundef %b) unnamed_addr {
start:
  %x = xor i8 %a, %b
  %z1 = zext i8 %x to i32
  %z2 = zext i8 %x to i32
  %r = add i32 %z1, %z2
  ret i32 %r
}

define noundef i32 @narrow_xor_const(i8 noundef %a) unnamed_addr {
start:
  %x = xor i8 %a, -1
  %z1 = zext i8 %x to i32
  %z2 = zext i8 %x to i32
  %r = add i32 %z1, %z2
  ret i32 %r
}

define noundef i32 @narrow_xor_i1(i1 noundef %a) unnamed_addr {
start:
  %x = xor i1 %a, true
  %z1 = zext i1 %x to i32
  %z2 = zext i1 %x to i32
  %r = add i32 %z1, %z2
  ret i32 %r
}

define noundef i32 @narrow_xor_i16(i16 noundef %a) unnamed_addr {
start:
  %x = xor i16 %a, -32768
  %z1 = zext i16 %x to i32
  %z2 = zext i16 %x to i32
  %r = add i32 %z1, %z2
  ret i32 %r
}

define noundef i32 @narrow_xor_arm(i8 noundef %a, i8 noundef %b, i1 noundef %c) unnamed_addr {
start:
  br i1 %c, label %yes, label %no

yes:
  %x = xor i8 %a, %b
  %z1 = zext i8 %x to i32
  %z2 = zext i8 %x to i32
  %z = add i32 %z1, %z2
  br label %join

no:
  br label %join

join:
  %p = phi i32 [ %z, %yes ], [ 7, %no ]
  ret i32 %p
}

define noundef i32 @narrow_add(i8 noundef %a, i8 noundef %b) unnamed_addr {
start:
  %x = add i8 %a, %b
  %z1 = zext i8 %x to i32
  %z2 = zext i8 %x to i32
  %r = add i32 %z1, %z2
  ret i32 %r
}

define noundef i32 @narrow_sub(i8 noundef %a, i8 noundef %b) unnamed_addr {
start:
  %x = sub i8 %a, %b
  %z1 = zext i8 %x to i32
  %z2 = zext i8 %x to i32
  %r = add i32 %z1, %z2
  ret i32 %r
}
"#;

#[test]
fn narrow_xor_in_place_checks_and_narrow_add_sub_are_refused() {
    for name in [
        "narrow_xor_local",
        "narrow_xor_const",
        "narrow_xor_i1",
        "narrow_xor_i16",
        "narrow_xor_arm",
    ] {
        let l = recant_lift::lift(NARROW_IN_PLACE, name).unwrap_or_else(|e| panic!("{name}: {e}"));
        let f = llvm_ir::read(NARROW_IN_PLACE, name).unwrap_or_else(|e| panic!("{name}: {e}"));
        let a_var = &l.program.vars[0].text;
        assert_eq!(
            l.values.get("x").map(String::as_str),
            Some(a_var.as_str()),
            "{name}: `%x` must update `{a_var}` in place"
        );
        check(&f, &l).unwrap_or_else(|e| panic!("{name}: {e}"));
    }

    for (name, op) in [("narrow_add", UpdateOp::Add), ("narrow_sub", UpdateOp::Sub)] {
        let mut l =
            recant_lift::lift(NARROW_IN_PLACE, name).unwrap_or_else(|e| panic!("{name}: {e}"));
        let f = llvm_ir::read(NARROW_IN_PLACE, name).unwrap_or_else(|e| panic!("{name}: {e}"));
        check(&f, &l).unwrap_or_else(|e| panic!("{name} baseline: {e}"));
        let a_var = l.program.vars[0].text.clone();
        let b_var = l.program.vars[1].text.clone();
        let old = l.values["x"].clone();
        assert_ne!(old, a_var, "{name}: lifter must keep narrow {op:?} Bennett");
        let n = l.program.procs[0].body.len() / 2;
        let i = l.program.procs[0].body[..n]
            .iter()
            .position(|s| matches!(&s.kind, StmtKind::Update { x, .. } if x.text == old))
            .expect("ancilla write");
        l.program.procs[0].body[i] =
            recant_lift::walk::update(op, &a_var, recant_lift::ops::var(&b_var));
        let rest = &mut l.program.procs[0].body[i + 1..=n];
        renamed(rest, &old, &a_var);
        l.values.insert("x".into(), a_var.clone());
        rebuild(&mut l);
        let err = check(&f, &l).expect_err(&format!(
            "{name}: narrow {op:?} mutated in place must be refused"
        ));
        let want = format!("`%x`'s ancilla `{a_var}` is not a fresh ancilla");
        assert_eq!(err, want, "{name}: unexpected refusal reason");
    }
}

/// With Z3 (#682): narrow `xor` update lemmas prove (local, masked `-1`, `i1`,
/// `i16`, and inside a branch arm), while narrow `add` and `sub` update lemmas
/// are refuted because carry/borrow escapes `< 2^w`.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn narrow_xor_update_lemmas_prove_and_narrow_add_sub_refute() {
    use lift_rules::Step;
    let z3 = crate::support::z3();
    for name in [
        "narrow_xor_local",
        "narrow_xor_const",
        "narrow_xor_i1",
        "narrow_xor_i16",
        "narrow_xor_arm",
    ] {
        let l = recant_lift::lift(NARROW_IN_PLACE, name).expect("lifts");
        let f = llvm_ir::read(NARROW_IN_PLACE, name).expect("reads");
        let found = check(&f, &l).expect("structural check");
        assert!(!found.lemmas.is_empty(), "{name}: has lemmas");
        for c in &found.lemmas {
            let v = cert::prove(&z3, c).expect("ran");
            assert_eq!(
                v.outcome,
                Outcome::Proved,
                "{name} lemma {}: {:?}",
                c.name,
                v.outcome
            );
        }
        let checked = l.checked().expect("wf");
        let whole =
            recant_smt::cert_lift::lift(&f, &checked, &recant_smt::cert_lift::Io::of(&l), name)
                .expect("whole lift cert");
        let v = cert::prove(&z3, &whole).expect("ran");
        assert_eq!(
            v.outcome,
            Outcome::Proved,
            "{name} whole lift: {:?}",
            v.outcome
        );
    }
    for (name, op) in [("narrow_add", UpdateOp::Add), ("narrow_sub", UpdateOp::Sub)] {
        let f = llvm_ir::read(NARROW_IN_PLACE, name).expect("reads");
        let i = &f.blocks[0].insts[0];
        let m = lift_rules::matched(i).expect("matched");
        let step = Step { op, u: 0, e: 1 };
        let c = lift_rules::update_lemma(i, &m, step).expect("built");
        let v = cert::prove(&z3, &c).expect("ran");
        assert!(
            matches!(v.outcome, Outcome::Refuted(_)),
            "{name} update lemma must refute: {:?}",
            v.outcome
        );
    }
}
