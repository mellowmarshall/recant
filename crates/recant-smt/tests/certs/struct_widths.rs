//! The widths and phi entries of the structural lift check (#572,
//! `lift_struct_widths`). #566 found that `lift_struct::check` passed the
//! lift of ill-typed text (a `select`'s `i1` condition swapped for an
//! `i32` name) with a certificate byte for byte the original's; the
//! readers' gates now refuse that text, and this pass is the second
//! defence. Each near miss is a real function's reading (`Func`) with one
//! use edited to a value of another width in the same function, checked
//! against the function's real lift: no gate is in the way. Each is
//! refused by the pass, by the function, the value and both widths. The
//! real readings pass.

use crate::support::demangled;
use recant_lift::Lifted;
use recant_smt::lift_struct;
use recant_smt::llvm_ir::{self, Arg, Func, Kind, Term};
use std::collections::HashMap;

type Pool = Vec<(String, Func, Lifted)>;

/// A named edit of a reading and the part of its refusal.
type Edit<F> = (&'static str, F, &'static str);

/// An edit of a reading.
type Change<'a> = Box<dyn Fn(&mut Func) + 'a>;

/// The fixtures' RV32IM IR as committed (`recant-lift-kernels/ir32`, no
/// compile): the kernels (with the workloads' arrays), the suite, the
/// gaps and the outputs.
const IR32: [&str; 4] = [
    include_str!("../../../recant-lift-kernels/ir32/kernels.ll"),
    include_str!("../../../recant-lift-kernels/ir32/suite.ll"),
    include_str!("../../../recant-lift-kernels/ir32/gaps.ll"),
    include_str!("../../../recant-lift-kernels/ir32/outputs.ll"),
];

/// Every function of [`IR32`] both readers take with no slice capacity,
/// with its reading and its lift.
fn pool() -> &'static Pool {
    static POOL: recant_meter::Once<Pool> = recant_meter::Once::new();
    POOL.get_or_init(|| {
        let mut out = Pool::new();
        for ir in IR32 {
            let (lg, sg) = (
                recant_lift::gate(ir).expect("gate"),
                llvm_ir::gate(ir).expect("gate"),
            );
            for s in llvm_ir::defines(ir) {
                let l = recant_lift::lift_gated(&lg, &s);
                if let (Ok(f), Ok(l)) = (llvm_ir::read_gated(&sg, &s), l) {
                    out.push((demangled(&s), f, l));
                }
            }
        }
        out
    })
}

/// Each use of a local value or constant in `f`: what the pass calls it,
/// the width it is used at, and the operand.
fn uses(f: &mut Func) -> Vec<(&'static str, u32, &mut Arg)> {
    let Func { blocks, rets, .. } = f;
    let mut out: Vec<(&'static str, u32, &mut Arg)> = Vec::new();
    for b in blocks.iter_mut() {
        for p in b.phis.iter_mut() {
            let w = p.width;
            out.extend(
                p.incoming
                    .iter_mut()
                    .map(|(a, _)| ("a phi's incoming value", w, a)),
            );
        }
        for i in b.insts.iter_mut() {
            let w = i.width;
            match &mut i.kind {
                Kind::Bin { a, b, .. } => {
                    out.push(("an operand", w, a));
                    out.push(("an operand", w, b));
                }
                Kind::Icmp { w: aw, a, b, .. } => {
                    out.push(("a compare's operand", *aw, a));
                    out.push(("a compare's operand", *aw, b));
                }
                Kind::Select(c, a, b) => {
                    out.push(("a select's condition", 1, c));
                    out.push(("a select's value", w, a));
                    out.push(("a select's value", w, b));
                }
                Kind::Cast { from, a, .. } => out.push(("a cast's operand", *from, a)),
                Kind::Freeze(a) => out.push(("a freeze's operand", w, a)),
                Kind::Call(_, args) => {
                    out.extend(args.iter_mut().map(|(aw, a)| ("a call's argument", *aw, a)))
                }
                Kind::Intrinsic(name, args) => {
                    let abs = name == "abs";
                    for (k, (a, _)) in args.iter_mut().enumerate() {
                        match (abs, k) {
                            (true, 1) => out.push(("`abs`'s flag", 1, a)),
                            _ => out.push(("an intrinsic's argument", w, a)),
                        }
                    }
                }
                Kind::Assume(c) => out.push(("an assumption", 1, c)),
                Kind::NoPanic { c, .. } => out.push(("a guarded panic's condition", 1, c)),
                Kind::Load { idx, from, .. } => out.push(("a load's index", *from, idx)),
                Kind::Store { idx, from, val, .. } => {
                    out.push(("a store's index", *from, idx));
                    out.push(("a store's value", w, val));
                }
            }
        }
        match &mut b.term {
            Term::CondBr(c, ..) => out.push(("a branch's condition", 1, c)),
            Term::Ret(xs) => out.extend(
                xs.iter_mut()
                    .zip(rets.iter())
                    .map(|(a, w)| ("a result word", *w, a)),
            ),
            Term::Br(_) | Term::Beyond => {}
        }
    }
    out
}

/// Each definition's width in `f`.
fn widths(f: &Func) -> HashMap<String, u32> {
    let mut d: HashMap<String, u32> = f.params.iter().map(|p| (p.name.clone(), p.width)).collect();
    for b in &f.blocks {
        d.extend(b.phis.iter().map(|p| (p.name.clone(), p.width)));
        d.extend(
            b.insts
                .iter()
                .filter_map(|i| Some((i.name.clone()?, i.width))),
        );
    }
    d
}

/// The first real function with a use called `what` and a value of
/// another width: its reading with that use edited to the value (or to a
/// name with no definition, when `undefined`), its lift and the edit.
fn near_miss(what: &str, undefined: bool) -> (String, Func, Lifted, String) {
    for (n, f, l) in pool() {
        let defs = widths(f);
        let mut g = f.clone();
        for (k, w, a) in uses(&mut g) {
            if k != what {
                continue;
            }
            let other = defs.iter().filter(|(_, d)| **d != w).min();
            let to = match (undefined, other) {
                (true, _) => "nope".to_string(),
                (false, Some((x, _))) => x.clone(),
                (false, None) => continue,
            };
            let edit = format!("{a:?} at width {w} -> `%{to}`");
            *a = Arg::Local(to);
            return (n.clone(), g, l.clone(), edit);
        }
    }
    // no function of the pool has a run-time store or an `assume` both
    // readers take: one is put into `crc32_step`'s reading, before its
    // return, with the use at another width
    let (n, f, l) = pool()
        .iter()
        .find(|(n, ..)| n.ends_with("crc32_step"))
        .expect("crc32_step");
    let one = |x: &str| Arg::Local(x.to_string());
    let (kind, edit) = match what {
        "an assumption" => (Kind::Assume(one("0")), "assume(i32 %0)"),
        "a store's index" => (
            store(one("_4.i"), Arg::Int(0)),
            "a store at the i1 %_4.i as an i32 index",
        ),
        "a store's value" => (
            store(Arg::Int(0), one("_4.i")),
            "a store of the i1 %_4.i as an i32",
        ),
        _ => panic!("no real function has {what} and a value of another width"),
    };
    let mut g = f.clone();
    let at = g.blocks[0].insts.len();
    g.blocks[0].insts.insert(
        at,
        llvm_ir::Ins {
            name: None,
            width: 32,
            kind,
        },
    );
    (n.clone(), g, l.clone(), format!("{edit} put in"))
}

/// A run-time store of `val` (32 bits) at the 32-bit index `idx`.
fn store(idx: Arg, val: Arg) -> Kind {
    Kind::Store {
        array: 0,
        off: 0,
        base: 0,
        len: 1,
        idx,
        from: 32,
        val,
    }
}

/// Each near miss is refused with `want` (and the pass's `what`).
fn refused(cases: &[(&str, bool, &str)]) {
    for (what, undefined, want) in cases {
        let (n, f, l, edit) = near_miss(what, *undefined);
        let e = lift_struct::check(&f, &l)
            .map(|_| ())
            .expect_err(&format!("{n}: {edit}: passed"));
        assert!(e.contains(want) && e.contains(what), "{n}: {edit}: {e}");
        assert!(
            e.contains(&format!("`{}`", f.name)),
            "{n}: the function: {e}"
        );
    }
}

/// The real readings: each passes the pass and the structural check.
#[test]
fn each_real_reading_of_the_pool_passes() {
    let pool = pool();
    assert!(pool.len() >= 50, "{} functions", pool.len());
    for (n, f, l) in pool {
        recant_smt::lift_struct_widths::check(f).unwrap_or_else(|e| panic!("{n}: {e}"));
        lift_struct::check(f, l).unwrap_or_else(|e| panic!("{n}: {e}"));
    }
}

/// #566's 4 forms on `crc32_step`, as the `Func` the checker read from the
/// text with its name rule off: each passed the structural check before
/// this pass (3 of them with the original's certificate text).
#[test]
fn the_four_forms_of_566_are_refused_by_the_width_pass() {
    let (_, f0, l) = pool()
        .iter()
        .find(|(n, ..)| n.ends_with("crc32_step"))
        .expect("crc32_step");
    let forms: [Edit<fn(&mut Func)>; 4] = [
        (
            "select i1 %0",
            |f| {
                let k = f.blocks[0]
                    .insts
                    .iter()
                    .position(|i| matches!(i.kind, Kind::Select(..)));
                if let Kind::Select(c, a, _) = &mut f.blocks[0].insts[k.expect("select")].kind {
                    (*c, *a) = (Arg::Local("0".into()), Arg::Local("_4.i".into()));
                }
            },
            "`%0` has width 32, used at width 1 (a select's condition)",
        ),
        (
            "xor i32 %shifted.i, %_4.i",
            |f| {
                for i in &mut f.blocks[0].insts {
                    if let (Some("0"), Kind::Bin { b, .. }) = (i.name.as_deref(), &mut i.kind) {
                        *b = Arg::Local("_4.i".into());
                    }
                }
            },
            "`%_4.i` has width 1, used at width 32 (an operand)",
        ),
        (
            "ret i32 %_4.i",
            |f| f.blocks[0].term = Term::Ret(vec![Arg::Local("_4.i".into())]),
            "`%_4.i` has width 1, used at width 32 (a result word)",
        ),
        (
            "xor i1 %bit, %crc",
            |f| {
                for i in &mut f.blocks[0].insts {
                    if let (Some("_4.i"), Kind::Bin { b, .. }) = (i.name.as_deref(), &mut i.kind) {
                        *b = Arg::Local("crc".into());
                    }
                }
            },
            "`%crc` has width 32, used at width 1 (an operand)",
        ),
    ];
    for (what, edit, want) in forms {
        let mut f = f0.clone();
        edit(&mut f);
        assert_ne!(f, *f0, "{what}: edited");
        let e = lift_struct::check(&f, l).map(|_| ()).expect_err(what);
        assert!(e.contains(want), "{what}: {e}");
    }
}

/// An operand at another width than its value's: a binary operation's,
/// a compare's, a cast's, a `freeze`'s, an intrinsic's argument and
/// `abs`'s `i1` flag.
#[test]
fn an_operand_at_another_width_is_refused() {
    refused(&[
        ("an operand", false, "used at width"),
        ("a compare's operand", false, "used at width"),
        ("a cast's operand", false, "used at width"),
        ("a freeze's operand", false, "used at width"),
        ("an intrinsic's argument", false, "used at width"),
        ("`abs`'s flag", false, "used at width 1"),
    ]);
}

/// A condition that is no `i1`: a `select`'s, a branch's, an
/// assumption's and a guarded panic's; and a `select`'s value.
#[test]
fn a_condition_of_another_width_is_refused() {
    refused(&[
        ("a select's condition", false, "used at width 1"),
        ("a select's value", false, "used at width"),
        ("a branch's condition", false, "used at width 1"),
        ("an assumption", false, "used at width 1"),
        ("a guarded panic's condition", false, "used at width 1"),
    ]);
}

/// A run-time load's index, a run-time store's index and value, a phi's
/// incoming value and a result word at another width; a use of a name no
/// line defines.
#[test]
fn a_memory_flow_or_result_use_at_another_width_is_refused() {
    refused(&[
        ("a load's index", false, "used at width"),
        ("a store's index", false, "used at width"),
        ("a store's value", false, "used at width"),
        ("a phi's incoming value", false, "used at width"),
        ("a result word", false, "used at width"),
        ("an operand", true, "`%nope` has no definition"),
    ]);
    // a return of more words than the function's result words
    let (n, f, l) = pool()
        .iter()
        .find(|(_, f, _)| f.rets.len() == 1)
        .expect("one word");
    let mut g = f.clone();
    for b in &mut g.blocks {
        if let Term::Ret(xs) = &mut b.term {
            xs.push(Arg::Int(0));
        }
    }
    let e = lift_struct::check(&g, l).map(|_| ()).expect_err(n);
    assert!(
        e.contains("a return of 2 words, 1 result words"),
        "{n}: {e}"
    );
}

/// A phi's entries against its block's edges (#572, the issue's third
/// item): an entry for a block that is no predecessor, a predecessor with
/// no entry, a predecessor named twice, and two entries for a block of
/// two edges with other values. `llvm-as` rejects each; the structural
/// check passed the first and the third (and a block named twice with
/// one value) with the original's certificate before this pass.
#[test]
fn a_phi_whose_entries_are_not_its_blocks_edges_is_refused() {
    let (n, f0, l) = pool()
        .iter()
        .find(|(n, ..)| n.ends_with("ops_branches"))
        .expect("ops_branches");
    let join = f0
        .blocks
        .iter()
        .position(|b| !b.phis.is_empty())
        .expect("a join");
    let entry = f0.blocks[0].label.clone();
    let first = f0.blocks[join].phis[0].incoming[0].1.clone();
    let p0 = f0.params[0].name.clone();
    let edits: Vec<Edit<Change<'_>>> = vec![
        (
            "an entry for no edge",
            Box::new(|f: &mut Func| {
                f.blocks[join].phis[0]
                    .incoming
                    .push((Arg::Local(p0.clone()), entry.clone()))
            }),
            "its block's edges are from",
        ),
        (
            "a predecessor with no entry",
            Box::new(|f: &mut Func| {
                f.blocks[join].phis[0].incoming.pop();
            }),
            "its block's edges are from",
        ),
        (
            "a predecessor named twice",
            Box::new(|f: &mut Func| {
                let e = f.blocks[join].phis[0].incoming[0].clone();
                f.blocks[join].phis[0].incoming.push(e)
            }),
            "its block's edges are from",
        ),
        (
            "two edges, two values",
            Box::new(|f: &mut Func| {
                // the predecessor of the first entry branches twice to the join
                let label = f.blocks[join].label.clone();
                let b = f
                    .blocks
                    .iter()
                    .position(|b| b.label == first)
                    .expect("the predecessor");
                f.blocks[b].term = Term::CondBr(Arg::Int(1), label.clone(), label);
                f.blocks[join].phis[0]
                    .incoming
                    .push((Arg::Int(7), first.clone()));
            }),
            "has two entries for",
        ),
    ];
    for (what, edit, want) in edits {
        let mut f = f0.clone();
        edit(&mut f);
        let e = lift_struct::check(&f, l)
            .map(|_| ())
            .expect_err(&format!("{n}: {what}"));
        assert!(e.contains(want), "{n}: {what}: {e}");
    }
}
