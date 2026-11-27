//! Shared helpers and fast Tier 1 representative checks for `algorithms`,
//! `egraph`, `optimized`, and `lift_checker` (#526).

use crate::algorithms::{LARGE, Which, claims, digest, routine};
use crate::lift_checker::{phis, refuse_in};
use crate::support::opt_programs::Real;
use crate::support::suite::{Expect, algos};
use crate::support::{Accepted, accepted, demangled, examples, ir, words};
use recant_lift::Lifted;
use recant_lift::rules::{Form, Pre, RULES, Rule, rule};
use recant_smt::lift_cfg::inv;
use recant_smt::lift_rules::{self, matched_in};
use recant_smt::lift_struct::{Found, check};
use recant_smt::llvm_ir::{self, Func};
use recant_syntax::ast::{BinOp, Expr, ExprKind, Stmt, StmtKind, UpdateOp};

/// Lift a single function by demangled name from `ir_text`.
pub(super) fn lift_sym(ir_text: &str, name: &str) -> (String, Func, Lifted) {
    let sym = llvm_ir::defines(ir_text)
        .into_iter()
        .find(|s| demangled(s) == name)
        .unwrap_or_else(|| panic!("no symbol {name}"));
    let f = llvm_ir::read(ir_text, &sym).unwrap_or_else(|e| panic!("{name}: {e}"));
    let l = recant_lift::lift(ir_text, &sym).unwrap_or_else(|e| panic!("{name}: {e}"));
    (format!("lifted {name}"), f, l)
}

/// Fast representative set of `Real` programs: every example plus 2 lifted kernels.
pub(super) fn sample_real_programs() -> Vec<Real> {
    let mut out = Vec::new();
    for ex in examples() {
        let n = ex.module.vars.len();
        let mut starts: Vec<Vec<u32>> = ex.runs.iter().map(|r| r.start.clone()).collect();
        starts.extend(
            words(8 * n + 1, 31)
                .chunks_exact(n)
                .take(4)
                .map(<[u32]>::to_vec),
        );
        out.push(Real {
            name: ex.file,
            module: ex.module,
            starts,
        });
    }
    for name in ["kernels::qr", "kernels::ops_inplace"] {
        let (label, _, l) = lift_sym(ir::ir_host(), name);
        let n = l.inputs.len() as u32;
        out.push(Real {
            name: label,
            module: l.module.clone(),
            starts: vec![
                l.store(&vec![1; n as usize]),
                l.store(&(2..n + 2).collect::<Vec<u32>>()),
            ],
        });
    }
    out
}

pub(super) fn check_suite_queries(all: &[&Accepted], full: bool) {
    let mut order: Vec<usize> = (0..all.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(all[i].compiled.program.machine.prog.len()));
    // Run both determinism builds of every algorithm concurrently across the
    // pool (longest-first) so the largest algorithm does not build twice
    // serially on one core.
    let jobs: Vec<(usize, u8)> = order
        .iter()
        .flat_map(|&idx| [(idx, 0u8), (idx, 1u8)])
        .collect();
    let results = recant_smt::cert_par::each(&jobs, |&(idx, pass)| {
        let x = all[idx];
        let which = if routine(x) { Which::All } else { Which::Lift };
        let (a, l, g) = claims(&[x], which);
        let d = digest(&a);
        let meta = (pass == 0).then(|| {
            let large = (which == Which::Lift).then_some(x.algo.path);
            let free = if x.lifted.headers.is_empty() {
                a.len() - usize::from(which == Which::All)
            } else {
                0
            };
            let structural =
                usize::from(x.lifted.headers.is_empty() && x.lifted.unrolled.is_empty());
            let wholes = a.iter().filter(|c| c.whole.is_some()).count();
            (a.len(), l, g, wholes, free, structural, large)
        });
        (idx, d, meta)
    });
    let (mut n, mut looped, mut big, mut wholes) = (0, 0, 0, 0);
    let (mut free_claims, mut large, mut structural) = (0, Vec::new(), 0);
    for [first, second] in results.as_chunks::<2>().0 {
        let (idx, d0, meta) = first;
        let (_, d1, _) = second;
        assert_eq!(d0, d1, "{}", all[*idx].algo.path);
        let (pn, pl, pg, pw, pf, ps, plg) = meta.expect("pass 0 metadata");
        n += pn;
        looped += pl;
        big += pg;
        wholes += pw;
        free_claims += pf;
        structural += ps;
        if let Some(path) = plg {
            large.push(path);
        }
    }
    if full {
        large.sort_unstable();
        let mut listed = LARGE.to_vec();
        listed.sort_unstable();
        assert_eq!(large, listed, "every LARGE algorithm is accepted");
        assert_eq!(n, 3 * all.len() - 2 * large.len());
        assert_eq!(wholes, free_claims - big - structural);
        println!(
            "suite: {} accepted, {looped} with a loop, {big} loop-free claims in the simulation form only, {structural} lift claims in the structural form",
            all.len()
        );
        for r in algos() {
            match r.expect {
                Expect::Lifts => {}
                Expect::NotInPlace(w) => println!("suite: refused: {}: {w}", r.path),
            }
        }
    }
}

#[test]
fn suite_certificate_queries_sample_builds_and_repeats() {
    let sample: Vec<&Accepted> = ["suite::bits::pop", "suite::arith::isqrt"]
        .into_iter()
        .map(|p| {
            accepted()
                .iter()
                .find(|x| x.algo.path == p)
                .unwrap_or_else(|| panic!("{p} accepted"))
        })
        .collect();
    check_suite_queries(&sample, false);
}

pub(super) fn checked(all: &[(String, Func, Lifted)]) -> Vec<Found> {
    all.iter()
        .map(|(n, f, l)| check(f, l).unwrap_or_else(|e| panic!("{n}: {e}")))
        .collect()
}

pub(super) fn check_loop_free_structural(all: &[(String, Func, Lifted)]) {
    let found: Vec<Found> = all
        .iter()
        .map(|(n, f, l)| check(f, l).unwrap_or_else(|e| panic!("{n}: {e}")))
        .collect();
    let instances: usize = found.iter().map(|f| f.instances).sum();
    let mut queries: Vec<&str> = found
        .iter()
        .flat_map(|f| f.lemmas.iter().map(|c| c.query.as_str()))
        .collect();
    queries.sort_unstable();
    queries.dedup();
    println!(
        "lift-struct: {} functions, {instances} rule instances, {} distinct lemmas, {} rules",
        all.len(),
        queries.len(),
        RULES.len()
    );
}

#[test]
fn loop_free_sample_passes_the_structural_check() {
    let ir_text = ir::ir_host();
    let sample = vec![
        phis(),
        lift_sym(ir_text, "kernels::qr"),
        lift_sym(ir_text, "kernels::ops_inplace"),
        lift_sym(ir_text, "kernels::ops_branches"),
    ];
    check_loop_free_structural(&sample);
}

/// The uncompute half rebuilt from the (changed) compute half.
pub(super) fn rebuild(l: &mut Lifted) {
    let body = &mut l.program.procs[0].body;
    let n = body.len() / 2;
    let tail = inv(&body[..n]).expect("no burn");
    body.truncate(n + 1);
    body.extend(tail);
}

/// `body` with every read of variable `from` reading `to`.
pub(super) fn renamed(body: &mut [Stmt], from: &str, to: &str) {
    let sub = |e: &Expr| lift_rules::subst(e, &|v| (v == from).then(|| recant_lift::ops::var(to)));
    for s in body {
        match &mut s.kind {
            StmtKind::Update { x, e, .. } => {
                if x.text == from {
                    x.text = to.to_string();
                }
                *e = sub(e);
            }
            StmtKind::If { c, t, f, d } => {
                *c = sub(c);
                *d = sub(d);
                renamed(t, from, to);
                renamed(f, from, to);
            }
            _ => {}
        }
    }
}

/// Does a statement of `body` read variable `x`?
fn reads(body: &[Stmt], x: &str) -> bool {
    let r = |e: &Expr| recant_lift::ops::reads(e, x);
    body.iter().any(|s| match &s.kind {
        StmtKind::Update { e, .. } => r(e),
        StmtKind::If { c, t, f, d } => r(c) || r(d) || reads(t, x) || reads(f, x),
        _ => false,
    })
}

/// The expression of the first top-level `x ^= e` whose `e` `pick` changes.
fn first_update(l: &mut Lifted, pick: &dyn Fn(&mut Expr) -> bool) -> bool {
    let n = l.program.procs[0].body.len();
    let half = &mut l.program.procs[0].body[..n / 2];
    for s in half.iter_mut() {
        if let StmtKind::Update { e, .. } = &mut s.kind
            && pick(e)
        {
            // the uncompute half follows it (both halves changed)
            let c: Vec<_> = l.program.procs[0].body[..n / 2].to_vec();
            let body = &mut l.program.procs[0].body;
            let tail = inv(&c).expect("no burn");
            body.truncate(n / 2 + 1);
            body.extend(tail);
            return true;
        }
    }
    false
}

/// The first function whose program has a statement `pick` changes, the
/// changed copy refused by the check.
fn refuse(all: &[(String, Func, Lifted)], what: &str, change: &dyn Fn(&mut Lifted) -> bool) {
    refuse_with(all, what, "", change);
}

/// [`refuse`], each refusal's message holding `why`.
fn refuse_with(
    all: &[(String, Func, Lifted)],
    what: &str,
    why: &str,
    change: &dyn Fn(&mut Lifted) -> bool,
) {
    refuse_in(all, what, why, &|_, l| change(l));
}

pub(super) fn check_lift_near_misses(make_all: &dyn Fn() -> Vec<(String, Func, Lifted)>) {
    // a wrong rule cited
    refuse(&make_all(), "rule cited", &|l| {
        let Some((k, _)) = l.rules.iter().find(|(_, r)| **r == "add") else {
            return false;
        };
        l.rules.insert(k.clone(), "sub");
        true
    });
    // wrong operands: the two operands of a binary expression swapped
    // where they differ (`a - b` as `b - a`)
    refuse(&make_all(), "operands swapped", &|l| {
        first_update(l, &|e| match &mut e.kind {
            ExprKind::Bin(BinOp::And, a, _) => match &mut a.kind {
                ExprKind::Bin(BinOp::Sub, x, y) if x != y => {
                    std::mem::swap(x, y);
                    true
                }
                _ => false,
            },
            _ => false,
        })
    });
    // a literal off by one
    refuse(&make_all(), "literal + 1", &|l| {
        first_update(l, &|e| match &mut e.kind {
            ExprKind::Bin(_, _, b) => match &mut b.kind {
                ExprKind::Lit(k) if *k > 1 && *k < 0xffff => {
                    *k += 1;
                    true
                }
                _ => false,
            },
            _ => false,
        })
    });
    // the uncompute half dropped a statement
    refuse(&make_all(), "uncompute short", &|l| {
        let b = &mut l.program.procs[0].body;
        b.len() > 3 && b.pop().is_some()
    });
    // the copy of the result reads another word
    refuse(&make_all(), "out reads 0", &|l| {
        let b = &mut l.program.procs[0].body;
        let n = b.len() / 2;
        match &mut b[n].kind {
            StmtKind::Update { e, .. } if !matches!(e.kind, ExprKind::Lit(0)) => {
                *e = recant_lift::ops::lit(0);
                true
            }
            _ => false,
        }
    });
    // a value's ancilla the same as another's (the first two values in
    // distinct variables: values updated in place share one)
    refuse(&make_all(), "shared ancilla", &|l| {
        let vs: Vec<(String, String)> = l.values.clone().into_iter().collect();
        let Some((a, vb)) = vs
            .iter()
            .find_map(|(a, va)| vs.iter().find(|(_, vb)| vb != va).map(|(_, vb)| (a, vb)))
        else {
            return false;
        };
        l.values.insert(a.clone(), vb.clone());
        true
    });
    // an update in place with another operator (#258): `+=` as `-=`,
    // `rotl=` as `rotr=` (a Bennett write is always `^=`)
    refuse(&make_all(), "in-place operator", &|l| {
        let n = l.program.procs[0].body.len() / 2;
        let c = &mut l.program.procs[0].body[..n];
        let Some(op) = c.iter_mut().find_map(|s| match &mut s.kind {
            StmtKind::Update { op, .. } if *op != UpdateOp::Xor => Some(op),
            _ => None,
        }) else {
            return false;
        };
        *op = match *op {
            UpdateOp::Add => UpdateOp::Sub,
            UpdateOp::Sub => UpdateOp::Add,
            UpdateOp::Rotl => UpdateOp::Rotr,
            UpdateOp::Rotr => UpdateOp::Rotl,
            UpdateOp::Xor => UpdateOp::Xor,
        };
        rebuild(l);
        true
    });
    // a live predecessor overwritten (#258): the first Bennett `t ^= x +
    // e` (or `t += x + e`) whose operand's variable `x` holds a direct `Loc::Var`
    // operand of the instruction and is read again later, made the update
    // `x += e`, the value's later reads renamed to `x`
    refuse_in(&make_all(), "live predecessor", "was updated", &|f, l| {
        let n = l.program.procs[0].body.len() / 2;
        let program = l.program.clone();
        let body = &mut l.program.procs[0].body;
        let var_of_operand = |arg: &recant_smt::llvm_ir::Arg| -> Option<&str> {
            let recant_smt::llvm_ir::Arg::Local(name) = arg else {
                return None;
            };
            if let Some(v) = l.values.get(name) {
                return Some(v.as_str());
            }
            f.params
                .iter()
                .position(|p| p.name == *name)
                .map(|idx| l.program.vars[idx].text.as_str())
        };
        let is_direct_add_var = |t: &str, x: &str| -> bool {
            f.blocks.iter().flat_map(|b| &b.insts).any(|ins| {
                let Some(name) = ins.name.as_deref() else {
                    return false;
                };
                if l.values.get(name).map(String::as_str) != Some(t) {
                    return false;
                }
                matches!(
                    &ins.kind,
                    recant_smt::llvm_ir::Kind::Bin { op, a, b, .. }
                        if op == "add"
                            && (var_of_operand(a) == Some(x) || var_of_operand(b) == Some(x))
                )
            })
        };
        for i in 0..n {
            let StmtKind::Update {
                op: UpdateOp::Xor | UpdateOp::Add,
                x: t,
                e,
            } = &body[i].kind
            else {
                continue;
            };
            let ExprKind::Bin(BinOp::Add, a, b) = &e.kind else {
                continue;
            };
            let (ExprKind::Var(x), t) = (&a.kind, t.text.clone()) else {
                continue;
            };
            let (x, b) = (x.text.clone(), (**b).clone());
            if !is_direct_add_var(&t, &x)
                || recant_lift::ops::reads(&b, &x)
                || !reads(&body[i + 1..n], &x)
            {
                continue;
            }
            let mut c = body[..n].to_vec();
            c[i] = recant_lift::walk::update(UpdateOp::Add, &x, b);
            renamed(&mut c[i + 1..], &t, &x);
            // a later update of `x` that reads `x` would be no update
            // (R-MIR's lowering refuses it): not this one
            if recant_mir::lower::lower(&recant_syntax::ast::Program {
                procs: vec![recant_syntax::ast::Procedure {
                    body: c.clone(),
                    ..program.procs[0].clone()
                }],
                ..program.clone()
            })
            .is_err()
            {
                continue;
            }
            body.splice(..n, c);
            for v in l.values.values_mut().filter(|v| **v == t) {
                *v = x.clone();
            }
            rebuild(l);
            return true;
        }
        false
    });
}

#[test]
fn near_misses_of_the_lift_sample_are_refused() {
    let ir_text = ir::ir_host();
    let sample = vec![
        phis(),
        lift_sym(ir_text, "kernels::qr"),
        lift_sym(ir_text, "kernels::ops_inplace"),
        lift_sym(ir_text, "kernels::ops_shift8"),
        lift_sym(ir_text, "kernels::ops_minmax"),
        lift_sym(ir_text, "kernels::crc32_byte"),
        lift_sym(ir_text, "kernels::q16::wrap_angle"),
    ];
    check_lift_near_misses(&|| sample.clone());
}

pub(super) fn check_wrong_precondition(all: &[(String, Func, Lifted)]) {
    let ins = all
        .iter()
        .flat_map(|(_, f, _)| f.blocks.iter().flat_map(|b| b.insts.iter()))
        .find(|i| matches!(&i.kind, llvm_ir::Kind::Bin { op, .. } if op == "add"))
        .expect("an add");
    const WRONG: Rule = Rule {
        name: "add",
        form: Form::Divide(recant_lift::llvm::Div::Udiv),
        pre: &[Pre::DivisorNonzero],
    };
    let table = |n: &str| if n == "add" { Some(&WRONG) } else { rule(n) };
    let e = matched_in(&table, ins).expect_err("refused");
    assert!(e.contains("preconditions"), "{e}");
    assert!(lift_rules::matched(ins).is_ok());
}

#[test]
fn a_rule_with_the_wrong_precondition_sample_is_refused() {
    check_wrong_precondition(&[phis()]);
}

#[test]
fn near_misses_of_pure_fold_and_additive_ancilla_are_refused() {
    const IR: &str = r#"target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
define noundef i32 @pure_and_add(i32 noundef %a, i32 noundef %b) unnamed_addr {
start:
  %m = and i32 %a, 1
  %p = mul i32 %a, %b
  %s = add i32 %p, %b
  %r = xor i32 %p, %a
  %t = xor i32 %s, %r
  %out = xor i32 %t, %m
  ret i32 %out
}
"#;
    let l = recant_lift::lift(IR, "pure_and_add").expect("lifts");
    let f = llvm_ir::read(IR, "pure_and_add").expect("reads");
    check(&f, &l).expect("as lifted passes structural check");
    assert!(!l.values.contains_key("m"), "`%m` is pure-folded");

    // 1. Fresh additive ancilla (`t += a * b`) altered to `t -= a * b` is refused.
    let mut bad_sub = l.clone();
    let p_var = bad_sub.values["p"].clone();
    let n = bad_sub.program.procs[0].body.len() / 2;
    let mut changed_sub = false;
    for s in &mut bad_sub.program.procs[0].body[..n] {
        if let StmtKind::Update { op, x, .. } = &mut s.kind
            && x.text == p_var
            && *op == UpdateOp::Add
        {
            *op = UpdateOp::Sub;
            changed_sub = true;
            break;
        }
    }
    assert!(changed_sub, "found additive ancilla write for `%p`");
    rebuild(&mut bad_sub);
    bad_sub.module = recant_mir::lower::lower(&bad_sub.program).expect("lowers");
    let e = check(&f, &bad_sub).expect_err("`t -= a * b` on fresh ancilla must be refused");
    assert!(e.contains("not its rule mul's instance"), "{e}");

    // 2. Updating `%a` in place before pure-folded `%m = and %a, 1` is consumed
    //    must be refused (`was updated`).
    const PIN_IR: &str = r#"target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
define noundef i32 @pin_check(i32 noundef %a, i32 noundef %b) unnamed_addr {
start:
  %m = and i32 %a, 1
  %s = add i32 %a, %b
  %t = mul i32 %s, %b
  %u = xor i32 %s, %t
  %out = mul i32 %u, %m
  ret i32 %out
}
"#;
    let pl = recant_lift::lift(PIN_IR, "pin_check").expect("lifts");
    let pf = llvm_ir::read(PIN_IR, "pin_check").expect("reads");
    check(&pf, &pl).expect("pin_check passes");
    let mut bad = pl.clone();
    let pn = bad.program.procs[0].body.len() / 2;
    let av = bad.program.vars[0].text.clone();
    let bv = bad.program.vars[1].text.clone();
    let sv = bad.values["s"].clone();
    let mut pc = bad.program.procs[0].body[..pn].to_vec();
    let si = pc
        .iter()
        .position(|st| matches!(&st.kind, StmtKind::Update { x, .. } if x.text == sv))
        .expect("`%s` statement");
    pc[si] = recant_lift::walk::update(UpdateOp::Add, &av, recant_lift::ops::var(&bv));
    renamed(&mut pc[si + 1..], &sv, &av);
    bad.program.procs[0].body.splice(..pn, pc);
    bad.values.insert("s".into(), av);
    rebuild(&mut bad);
    bad.module = recant_mir::lower::lower(&bad.program).expect("lowers");
    let e2 = check(&pf, &bad).expect_err("overwriting pure-pinned `%a` must be refused");
    assert!(e2.contains("was updated"), "{e2}");
}

#[test]
fn long_folded_freeze_chain_checks_without_recursion_and_enforces_freshness() {
    use recant_smt::llvm_ir::{Arg as LArg, Ins, Kind};

    // 2,000 single-use `freeze` hops fold to the same 1-node expression; caching
    // `Loc::Pure { expr, nodes, deps }` handles the chain in O(1) stack depth
    // and O(n) time instead of quadratic re-expansion (#658).
    let ir = "\
target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"
define noundef i32 @freeze_chain(i32 noundef %a, i32 noundef %b) unnamed_addr {
start:
  %s = add i32 %a, %b
  %t = mul i32 %s, %b
  %u = xor i32 %s, %t
  %out = mul i32 %u, %a
  %z = add i32 %out, %b
  %res = xor i32 %out, %z
  ret i32 %res
}
";
    let mut l = recant_lift::lift(ir, "freeze_chain").expect("base lifts");
    let mut f = llvm_ir::read(ir, "freeze_chain").expect("base reads");

    // Splice a 2,000-hop `freeze` chain (`%a -> %f0 -> ... -> %f1999`) into `f`
    // and cite `"freeze"` in `l.rules` without allocating ancillas in `l.values`.
    const HOPS: usize = 2_000;
    let mut freezes = Vec::with_capacity(HOPS);
    let mut prev = String::from("a");
    for i in 0..HOPS {
        let next = format!("f{i}");
        freezes.push(Ins {
            name: Some(next.clone()),
            width: 32,
            kind: Kind::Freeze(LArg::Local(prev)),
        });
        l.rules.insert(next.clone(), "freeze");
        prev = next;
    }
    let out_ins = f.blocks[0]
        .insts
        .iter_mut()
        .find(|i| i.name.as_deref() == Some("out"))
        .expect("`%out`");
    out_ins.kind = Kind::Bin {
        op: "mul".into(),
        flags: vec![],
        a: LArg::Local("u".into()),
        b: LArg::Local(prev),
    };
    f.blocks[0].insts.splice(0..0, freezes);

    assert!(
        !l.values.contains_key("f1999"),
        "final freeze is pure-folded"
    );
    check(&f, &l).expect("2,000-hop freeze chain passes structural check");

    // Overwriting leaf `%a` in place before `%f1999` is consumed must still be refused.
    let mut bad = l.clone();
    let n = bad.program.procs[0].body.len() / 2;
    let av = bad.program.vars[0].text.clone();
    let bv = bad.program.vars[1].text.clone();
    let sv = bad.values["s"].clone();
    let mut c = bad.program.procs[0].body[..n].to_vec();
    let si = c
        .iter()
        .position(|st| matches!(&st.kind, StmtKind::Update { x, .. } if x.text == sv))
        .expect("`%s` statement");
    c[si] = recant_lift::walk::update(UpdateOp::Add, &av, recant_lift::ops::var(&bv));
    renamed(&mut c[si + 1..], &sv, &av);
    bad.program.procs[0].body.splice(..n, c);
    bad.values.insert("s".into(), av);
    rebuild(&mut bad);
    bad.module = recant_mir::lower::lower(&bad.program).expect("lowers");
    let e = check(&f, &bad).expect_err("stale leaf `%a` through 2,000-hop freeze chain must fail");
    assert!(e.contains("was updated"), "{e}");

    // 9 doubling adds produce a permitted 1,023-node tree; 2,000 chained `freeze`
    // hops over it share the cached `Rc<PureVal>` without duplicating nodes and
    // still refuse stale reads if `%a` is updated in place (#660).
    let mut big_l = recant_lift::lift(ir, "freeze_chain").expect("base lifts");
    let mut big_f = llvm_ir::read(ir, "freeze_chain").expect("base reads");
    let mut prefix = Vec::with_capacity(9 + HOPS);
    let mut big_prev = String::from("a");
    for i in 0..9 {
        let next = format!("d{i}");
        prefix.push(Ins {
            name: Some(next.clone()),
            width: 32,
            kind: Kind::Bin {
                op: "add".into(),
                flags: vec![],
                a: LArg::Local(big_prev.clone()),
                b: LArg::Local(big_prev),
            },
        });
        big_l.rules.insert(next.clone(), "add");
        big_prev = next;
    }
    for i in 0..HOPS {
        let next = format!("bf{i}");
        prefix.push(Ins {
            name: Some(next.clone()),
            width: 32,
            kind: Kind::Freeze(LArg::Local(big_prev)),
        });
        big_l.rules.insert(next.clone(), "freeze");
        big_prev = next;
    }
    let big_out = big_f.blocks[0]
        .insts
        .iter_mut()
        .find(|i| i.name.as_deref() == Some("out"))
        .expect("`%out`");
    big_out.kind = Kind::Bin {
        op: "mul".into(),
        flags: vec![],
        a: LArg::Local("u".into()),
        b: LArg::Local(big_prev),
    };
    big_f.blocks[0].insts.splice(0..0, prefix);
    let av0 = big_l.program.vars[0].text.clone();
    let outv0 = big_l
        .values
        .get("out")
        .cloned()
        .unwrap_or_else(|| big_l.program.vars[big_l.outputs[0]].text.clone());
    let mut big_expr = recant_lift::ops::var(&av0);
    for _ in 0..9 {
        big_expr =
            recant_lift::ops::bin(recant_syntax::ast::BinOp::Add, big_expr.clone(), big_expr);
    }
    let bn = big_l.program.procs[0].body.len() / 2;
    let oi = big_l.program.procs[0].body[..=bn]
        .iter()
        .position(|st| matches!(&st.kind, StmtKind::Update { x, .. } if x.text == outv0))
        .expect("`%out` statement");
    let StmtKind::Update {
        op: out_op,
        e: out_e,
        ..
    } = &big_l.program.procs[0].body[oi].kind
    else {
        panic!("`%out` must be an update");
    };
    let recant_syntax::ast::ExprKind::Bin(recant_syntax::ast::BinOp::Mul, u_expr, _) = &out_e.kind
    else {
        panic!("`%out` RHS must be a mul");
    };
    let out_mul =
        recant_lift::ops::bin(recant_syntax::ast::BinOp::Mul, (**u_expr).clone(), big_expr);
    big_l.program.procs[0].body[oi] = recant_lift::walk::update(*out_op, &outv0, out_mul);
    rebuild(&mut big_l);
    big_l.module = recant_mir::lower::lower(&big_l.program).expect("lowers");
    check(&big_f, &big_l).expect("1,023-node tree + 2,000-hop freeze chain passes check");

    let mut big_bad = big_l.clone();
    let bn2 = big_bad.program.procs[0].body.len() / 2;
    let bav = big_bad.program.vars[0].text.clone();
    let bbv = big_bad.program.vars[1].text.clone();
    let bsv = big_bad.values["s"].clone();
    let mut bc2 = big_bad.program.procs[0].body[..bn2].to_vec();
    let bsi = bc2
        .iter()
        .position(|st| matches!(&st.kind, StmtKind::Update { x, .. } if x.text == bsv))
        .expect("`%s` statement");
    bc2[bsi] = recant_lift::walk::update(UpdateOp::Add, &bav, recant_lift::ops::var(&bbv));
    renamed(&mut bc2[bsi + 1..], &bsv, &bav);
    big_bad.program.procs[0].body.splice(..bn2, bc2);
    big_bad.values.insert("s".into(), bav);
    rebuild(&mut big_bad);
    big_bad.module = recant_mir::lower::lower(&big_bad.program).expect("lowers");
    let e_big = check(&big_f, &big_bad)
        .expect_err("stale leaf `%a` through 1,023-node + 2,000-hop freeze chain must fail");
    assert!(e_big.contains("was updated"), "{e_big}");

    // An adversarial DAG of repeated pure adds omitted from `l.values` must be
    // refused by the node-count guard before allocating an exponential AST.
    let mut dag = String::from(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\n\
         define noundef i32 @fold_dag(i32 noundef %a) unnamed_addr {\n\
         start:\n",
    );
    let mut p = String::from("%a");
    for i in 0..20 {
        let next = format!("%d{i}");
        dag.push_str(&format!("  {next} = add i32 {p}, {p}\n"));
        p = next;
    }
    dag.push_str(&format!("  ret i32 {p}\n}}\n"));
    let mut dl = recant_lift::lift(&dag, "fold_dag").expect("dag lifts");
    let df = llvm_ir::read(&dag, "fold_dag").expect("dag reads");
    dl.values.clear();
    let e_dag = check(&df, &dl).expect_err("exponential folded DAG must be refused");
    assert!(e_dag.contains("exceeds"), "{e_dag}");
}

/// #672 structural checks and near misses:
/// - additive output copy (`out += a + b`) is accepted, while `out -= a + b`,
///   `out += a ^ b`, and an output copy reading `out` (`out += out + a`) are
///   refused;
/// - an algebraic zero (`%z = and %a, 0 -> 0`) drops its leaf dependency after
///   checking `%a` fresh at `%z`, so overwriting `%a` later is accepted while
///   overwriting `%a` *before* `%z` is still refused;
/// - `sim_lift` accepts a looped function whose pre-loop `freeze` stays in the
///   loop header while a dead pre-loop instruction folds away.
#[test]
fn pure_fold_dead_zero_and_additive_return_copies_and_near_misses() {
    const DL: &str = r#"target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128""#;

    // 1. Additive return copy + near misses (`mul` folds into `out += a * b`).
    let add_ret = format!(
        "{DL}\ndefine noundef i32 @add_ret(i32 noundef %a, i32 noundef %b) unnamed_addr {{\nstart:\n  %s = mul i32 %a, %b\n  ret i32 %s\n}}\n"
    );
    let l = recant_lift::lift(&add_ret, "add_ret").expect("lifts");
    let f = llvm_ir::read(&add_ret, "add_ret").expect("reads");
    check(&f, &l).expect("additive return copy passes structural check");

    // Near miss 1a: `out -= a + b` (wrong op).
    let mut bad_sub = l.clone();
    if let StmtKind::Update { op, .. } = &mut bad_sub.program.procs[0].body[0].kind {
        *op = UpdateOp::Sub;
    }
    bad_sub.module = recant_mir::lower::lower(&bad_sub.program).expect("lowers");
    let e = check(&f, &bad_sub).expect_err("`out -=` must be refused");
    assert!(e.contains("result words"), "{e}");

    // Near miss 1b: `out += a ^ b` (wrong expr).
    let mut bad_expr = l.clone();
    if let StmtKind::Update { e, .. } = &mut bad_expr.program.procs[0].body[0].kind {
        *e = recant_lift::ops::bin(
            BinOp::Xor,
            recant_lift::ops::var(&l.program.vars[0].text),
            recant_lift::ops::var(&l.program.vars[1].text),
        );
    }
    bad_expr.module = recant_mir::lower::lower(&bad_expr.program).expect("lowers");
    let e = check(&f, &bad_expr).expect_err("wrong additive return expr must be refused");
    assert!(e.contains("result words"), "{e}");

    // Near miss 1c: multi-output copy where `out1 += out0` replaces the
    // returned expression with another output var (refused by `ge == we`).
    let multi_ret = format!(
        "{DL}\ndefine {{ i32, i32 }} @multi_ret(i32 noundef %a, i32 noundef %b) unnamed_addr {{\nstart:\n  %s = mul i32 %a, %b\n  %t = add i32 %a, %b\n  %p0 = insertvalue {{ i32, i32 }} poison, i32 %s, 0\n  %p1 = insertvalue {{ i32, i32 }} %p0, i32 %t, 1\n  ret {{ i32, i32 }} %p1\n}}\n"
    );
    let lm = recant_lift::lift(&multi_ret, "multi_ret").expect("lifts");
    let fm = llvm_ir::read(&multi_ret, "multi_ret").expect("reads");
    check(&fm, &lm).expect("multi-word return passes");
    let mut bad_out_read = lm.clone();
    let n_c = (bad_out_read.program.procs[0].body.len() - 2) / 2;
    let out0_name = bad_out_read.program.vars[bad_out_read.outputs[0]]
        .text
        .clone();
    if let StmtKind::Update { op, e, .. } = &mut bad_out_read.program.procs[0].body[n_c + 1].kind {
        *op = UpdateOp::Add;
        *e = recant_lift::ops::var(&out0_name);
    }
    bad_out_read.module = recant_mir::lower::lower(&bad_out_read.program).expect("lowers");
    let e = check(&fm, &bad_out_read).expect_err("copy reading another output must be refused");
    assert!(e.contains("result words"), "{e}");

    // 2. Folded algebraic zero (`and %a, 0 -> 0`) allows later overwrite of `%a`,
    //    but overwriting `%a` *before* `and %a, 0` is still refused.
    let zero_ir = format!(
        "{DL}\ndefine noundef i32 @zero_dep(i32 noundef %a, i32 noundef %b) unnamed_addr {{\nstart:\n  %z = and i32 %a, 0\n  %s = add i32 %a, %b\n  %r = xor i32 %s, %z\n  ret i32 %r\n}}\n"
    );
    let lz = recant_lift::lift(&zero_ir, "zero_dep").expect("lifts");
    let fz = llvm_ir::read(&zero_ir, "zero_dep").expect("reads");
    assert!(
        !lz.values.contains_key("z"),
        "`and %a, 0` folds as zero atom"
    );
    check(&fz, &lz).expect("algebraic zero surviving later in-place overwrite passes");

    // Mutate `%s = add %a, %b` to execute *before* `%z = and %a, 0` in `fz` while
    // updating `%a` in place in `lz`: `check_arg_fresh` at `%z` must refuse it.
    let stale_ir = format!(
        "{DL}\ndefine noundef i32 @stale_zero(i32 noundef %a, i32 noundef %b) unnamed_addr {{\nstart:\n  %s = add i32 %a, %b\n  %z = and i32 %a, 0\n  %r = xor i32 %s, %z\n  ret i32 %r\n}}\n"
    );
    let ls = recant_lift::lift(&stale_ir, "stale_zero").expect("lifts");
    let fs = llvm_ir::read(&stale_ir, "stale_zero").expect("reads");
    check(&fs, &ls).expect("honest lift passes");
    let mut bad_stale = ls.clone();
    let av = bad_stale.program.vars[0].text.clone();
    let bv = bad_stale.program.vars[1].text.clone();
    let sv = bad_stale.values["s"].clone();
    let bn = bad_stale.program.procs[0].body.len() / 2;
    let mut c = bad_stale.program.procs[0].body[..bn].to_vec();
    let si = c
        .iter()
        .position(|st| matches!(&st.kind, StmtKind::Update { x, .. } if x.text == sv))
        .expect("`%s` statement");
    c[si] = recant_lift::walk::update(UpdateOp::Add, &av, recant_lift::ops::var(&bv));
    renamed(&mut c[si + 1..], &sv, &av);
    bad_stale.program.procs[0].body.splice(..bn, c);
    renamed(&mut bad_stale.program.procs[0].body[bn..bn + 1], &sv, &av);
    bad_stale.values.insert("s".into(), av);
    rebuild(&mut bad_stale);
    bad_stale.module = recant_mir::lower::lower(&bad_stale.program).expect("lowers");
    let e = check(&fs, &bad_stale).expect_err("stale `%a` at `and %a, 0` must be refused");
    assert!(e.contains("was updated"), "{e}");

    // 3. Looped function with pre-loop `add %a, 0` atom + dead pure inst passes
    //    both `lift_struct` and `sim_lift`.
    let loop_ir = format!(
        "{DL}\ndefine noundef i32 @loop_atom(i32 noundef %a, i32 noundef %n) unnamed_addr {{\nstart:\n  %dead = add i32 %a, 99\n  %kept = add i32 %a, 0\n  br label %loop\nloop:\n  %i = phi i32 [ 0, %start ], [ %i1, %loop ]\n  %acc = phi i32 [ 0, %start ], [ %acc1, %loop ]\n  %acc1 = add i32 %acc, %kept\n  %i1 = add i32 %i, 1\n  %done = icmp eq i32 %i1, %n\n  br i1 %done, label %exit, label %loop\nexit:\n  ret i32 %acc1\n}}\n"
    );
    let ll = recant_lift::lift(&loop_ir, "loop_atom").expect("lifts");
    let fl = llvm_ir::read(&loop_ir, "loop_atom").expect("reads");
    check(&fl, &ll).expect("loop_atom passes lift_struct");
    recant_smt::sim_lift::lift(&fl, &ll, "loop_atom").expect("loop_atom passes sim_lift");
}
