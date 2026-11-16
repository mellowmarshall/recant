//! Shared helpers and fast Tier 1 checks for nested loops and guarded rotations (#526).

use crate::lift_checker_cases::lift_sym;
use crate::lift_loops::{
    by_two, changed, counter_of, cycles, each, first, recount_stmt, rotates, two_for_one,
};
use crate::support::{gaps_ir, suite};
use recant_lift::Lifted;
use recant_lift::relation::Holds;
use recant_smt::lift_rules;
use recant_smt::lift_struct::check;
use recant_smt::llvm_ir::{self, Arg, Func};
use recant_syntax::ast::{Stmt, StmtKind, UpdateOp};

pub(super) fn check_nested_near_misses(f: &Func, l: &Lifted) {
    check(f, l).expect("the lifter's statements pass");
    let mut late = l.clone();
    late.unrolled.rotate_left(1);
    let e = check(f, &late).expect_err("inner before outer");
    assert!(e.contains("no block %bb4~0"), "{e}");
    let mut short = l.clone();
    short.unrolled[2].times -= 1;
    assert!(check(f, &short).is_err(), "an inner copy one short");
    let mut cross = l.clone();
    let inner = cross
        .headers
        .iter()
        .position(|h| h.block == "bb4~1")
        .expect("an inner header");
    cross.headers[inner].block = "bb3.preheader".to_string();
    assert!(check(f, &cross).is_err(), "an inner header stated as outer");
    let mut moved = l.clone();
    let i0 = moved
        .headers
        .iter()
        .position(|h| h.block == "bb4~0" && h.iteration == Some(2))
        .expect("inner header 0.2");
    let i1 = moved
        .headers
        .iter()
        .position(|h| h.block == "bb4~1" && h.iteration == Some(2))
        .expect("inner header 1.2");
    let (a, b) = (moved.headers[i0].clone(), moved.headers[i1].clone());
    moved.headers[i0].holds = b.holds;
    moved.headers[i1].holds = a.holds;
    assert!(check(f, &moved).is_err(), "two copies' relations swapped");
    // the mark of inner copy 1's iteration 0 on the counter of inner copy
    // 0's iteration 0 (with its header moved there): at that mark the
    // counter is 1, not 0
    let at = |b: &str, j: usize| {
        let h = l
            .headers
            .iter()
            .find(|h| h.block == b && h.iteration == Some(j))
            .expect("a header");
        (h.counter, l.program.vars[h.counter].text.clone())
    };
    let ((o, old), (n, new)) = (at("bb4~1", 0), at("bb4~0", 0));
    let mut shared = l.clone();
    for h in shared.headers.iter_mut().filter(|h| h.counter == o) {
        h.counter = n;
        h.holds.swap(o, n);
        h.holds[o] = Holds::Zero;
    }
    let e = changed(f, &shared, &mut |st: &mut Stmt| {
        if counter_of(st).as_deref() == Some(old.as_str()) {
            recount_stmt(st, &new);
        }
    })
    .expect_err("an inner mark on another copy's counter");
    assert!(e.contains("not the mark on a fresh counter"), "{e}");
}

#[test]
fn near_misses_of_nested_loops_sample_are_refused() {
    let (_, f, l) = lift_sym(gaps_ir(), "gaps::nested");
    check_nested_near_misses(&f, &l);
}

pub(super) fn check_guarded_rotations_near_misses(f: &Func, l: &Lifted) {
    check(f, l).expect("the real lift passes");
    let refused = |what: &str, change: &mut dyn FnMut(&mut Stmt)| {
        let e = changed(f, l, change).expect_err(what);
        println!("near miss: {what}: refused: {e}");
    };
    refused(
        "the rotation turns left",
        &mut first(|st: &mut Stmt| {
            if let StmtKind::Loop { r, .. } = &mut st.kind
                && let StmtKind::Update { op, .. } = &mut r[0].kind
            {
                *op = UpdateOp::Rotl;
            }
        }),
    );
    refused(
        "the rotation runs unguarded, in the body",
        &mut first(|st: &mut Stmt| {
            if let StmtKind::Loop { b, r, .. } = &mut st.kind {
                b.push(r.remove(0));
            }
        }),
    );
    refused(
        "the rotation dropped",
        &mut first(|st: &mut Stmt| {
            if let StmtKind::Loop { r, .. } = &mut st.kind {
                r.clear();
            }
        }),
    );
    // every inner loop's counter (inside the unrolled iterations; the
    // first rotating loop is `bb8`'s, before them) steps by 2
    let mut n = 0;
    refused("the inner loops' counter steps by 2", &mut |st| {
        if rotates(st) {
            n += 1;
            if n > 1 {
                by_two(st);
            }
        }
    });
    // the inner loop of the outer loop's iteration 1 in iteration 0's place
    let mut loops = Vec::new();
    let mut c = l.program.procs[0].body.clone();
    each(&mut c, &mut |st| {
        if rotates(st) {
            loops.push(st.clone());
        }
    });
    assert!(loops.len() >= 3, "{} rotating loops", loops.len());
    let mut seen = 0;
    refused("the inner loop in the wrong iteration", &mut |st| {
        if rotates(st) {
            seen += 1;
            if seen == 2 {
                *st = loops[2].clone();
            }
        }
    });
    // a stale value across the inner loop: after it, a read of the outer
    // phi's ancilla (the value before the loop) for the loop's state
    let state = |n: &str| l.values.get(n).cloned().expect("an ancilla");
    let (now, before) = (state("v.sroa.0.1~0"), state("v.sroa.0.1.ph~0"));
    let mut after = false;
    refused("a stale value across the inner loop", &mut |st| {
        if rotates(st) {
            after = true;
        } else if after
            && let StmtKind::Update { e, .. } = &mut st.kind
            && recant_lift::ops::reads(e, &now)
        {
            *e = lift_rules::subst(e, &|x| (x == now).then(|| recant_lift::ops::var(&before)));
            after = false;
        }
    });
    // `bb8`'s guard in the reading is `u & 2`: no rotation is under it (refused by
    // the walk, before the bound), and the bound reads the loop with any
    // value at its exit (no `.in` phi: not as a shift loop)
    let mut g = f.clone();
    for blk in g.blocks.iter_mut().filter(|b| b.label == "bb8") {
        for i in &mut blk.insts {
            if let llvm_ir::Kind::Bin { op, b, .. } = &mut i.kind
                && op == "and"
                && *b == Arg::Int(1)
            {
                *b = Arg::Int(2);
            }
        }
    }
    let e = check(&g, l).expect_err("bb8's guard is u & 2");
    println!("near miss: bb8's guard is u & 2: refused: {e}");
    assert!(e.contains("left over"), "{e}");
    let bb8 = |f: &Func| {
        let un = recant_smt::llvm_unroll::by(f, &l.unrolled).expect("unrolled");
        let s = recant_smt::llvm_summary::summarized(&un);
        let b = s
            .blocks
            .iter()
            .find(|b| b.label == "bb8")
            .expect("bb8")
            .clone();
        b.phis.iter().any(|p| p.name.ends_with(".in"))
    };
    assert!(bb8(f), "bb8 is summarized as a shift loop");
    assert!(
        !bb8(&g),
        "bb8 under a wrong guard is summarized as a shift loop"
    );
    // `bb8` going on while `u` is odd (`icmp ne`, the arms kept): not a
    // shift loop either
    let mut odd = f.clone();
    for blk in odd.blocks.iter_mut().filter(|b| b.label == "bb8") {
        for i in &mut blk.insts {
            if let llvm_ir::Kind::Icmp { pred, .. } = &mut i.kind {
                *pred = "ne".to_string();
            }
        }
    }
    assert!(
        !bb8(&odd),
        "bb8 going on while odd is summarized as a shift loop"
    );
    assert!(check(&odd, l).is_err(), "bb8 going on while odd");
    // a summary's name already the function's: the loop is left (a cycle)
    let mut clash = f.clone();
    let un = recant_smt::llvm_unroll::by(&clash, &l.unrolled).expect("unrolled");
    assert!(cycles(&recant_smt::llvm_summary::summarized(&un)).is_empty());
    clash.blocks[0].insts[0].name = Some("u.sroa.0.1.in".into());
    let un = recant_smt::llvm_unroll::by(&clash, &l.unrolled).expect("unrolled");
    let left = cycles(&recant_smt::llvm_summary::summarized(&un));
    assert_eq!(left, ["bb8"], "a summary over a name the function has");
    // `bb8` shifting twice (`%11b = lshr %u, 1` by the back edge), lifted
    // as two rotations: the second is of a rotated variable
    let mut twice = f.clone();
    let blk = twice
        .blocks
        .iter_mut()
        .find(|b| b.label == "bb8")
        .expect("bb8");
    let at = blk
        .insts
        .iter()
        .position(|i| i.name.as_deref() == Some("11"))
        .expect("%11");
    let mut again = blk.insts[at].clone();
    again.name = Some("11b".into());
    blk.insts.insert(at + 1, again);
    for (a, from) in &mut blk.phis[0].incoming {
        if from == "bb8" {
            *a = Arg::Local("11b".into());
        }
    }
    let mut l2 = l.clone();
    l2.rules.insert("11b".into(), "lshr");
    let e = changed(
        &twice,
        &l2,
        &mut first(|st: &mut Stmt| {
            if let StmtKind::Loop { r, .. } = &mut st.kind {
                r.push(r[0].clone());
            }
        }),
    )
    .expect_err("two rotations of one value");
    println!("near miss: bb8 shifts twice: refused: {e}");
    // `bb6`'s back edge going on while `(u | v) & 2 == 0` (and the lifted
    // exit test so too): its phis are not even at the top
    let mut back = f.clone();
    for blk in back.blocks.iter_mut().filter(|b| b.label == "bb6") {
        for i in &mut blk.insts {
            if let llvm_ir::Kind::Bin { op, b, .. } = &mut i.kind
                && op == "and"
                && *b == Arg::Int(1)
            {
                *b = Arg::Int(2);
            }
        }
    }
    let mut n6 = 0;
    let e = changed(&back, l, &mut |st: &mut Stmt| {
        if let StmtKind::Loop { b, c, .. } = &mut st.kind
            && b.len() > 2
        {
            n6 += 1;
            if n6 == 1 {
                *c = two_for_one(c);
            }
        }
    })
    .expect_err("bb6's back edge on & 2");
    println!("near miss: bb6's back edge on & 2: refused: {e}");
    assert!(e.contains("bb6"), "{e}");
}

#[test]
fn near_misses_of_guarded_rotations_sample_are_refused() {
    let (_, f, l) = lift_sym(suite::ir(), "suite::arith::gcd");
    check_guarded_rotations_near_misses(&f, &l);
}
