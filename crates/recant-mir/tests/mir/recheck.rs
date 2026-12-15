//! The incremental well-formedness check (`wf::Kept::recheck`, issue #189)
//! gives the whole check's verdict and result: on single-block mistakes
//! of every example and of generated programs, and on each path (the
//! local one and each reason for the whole one).

#[allow(dead_code)] // the run lines and the stores serve programs.rs and differential.rs
use crate::support;

use recant_mir::ir::{Block, Expr, Instr, Label, Link, Module, Proc, Region, Value};
use recant_mir::lower::lower;
use recant_mir::wf::{self, Kept, Path, Whole};
use std::sync::Arc;
use support::{examples, programs};

fn module(src: &str) -> Module {
    let m = lower(&recant_syntax::parse(src).expect("parses")).expect("lowers");
    assert!(wf::check(&m).is_ok());
    m
}

fn kept(m: &Module) -> Kept {
    wf::check(m).expect("well formed").kept()
}

fn place(m: &mut Module, proc: Option<usize>) -> &mut Proc {
    match proc {
        Some(i) => &mut m.procs[i],
        None => &mut m.main,
    }
}

/// `recheck` against `base` and the whole check of `m` agree: the verdict,
/// and on a pass what each procedure's check found out. The path taken.
fn agree(k: &Kept, m: &Module, proc: Option<usize>, what: &str) -> (bool, Path) {
    let (local, path) = k.recheck(m, proc);
    let whole = wf::check(m);
    assert_eq!(local.is_ok(), whole.is_ok(), "{what}: {path:?} {local:?}");
    if let (Ok(a), Ok(b)) = (&local, &whole) {
        assert!(
            a.procs().map(|p| p.1).eq(b.procs().map(|p| p.1)),
            "{what}: the infos differ"
        );
    }
    (whole.is_ok(), path)
}

/// Every value slot of an expression, set to `f` of its value.
fn map_expr(e: &mut Expr, f: &mut impl FnMut(Value) -> Value) {
    match e {
        Expr::Lit(_) => {}
        Expr::Val(v) => *v = f(*v),
        Expr::Bin(_, a, b) => {
            map_expr(a, f);
            map_expr(b, f);
        }
        Expr::Not(a) | Expr::Shift(_, a, _) => map_expr(a, f),
        Expr::Wide(_, args) => args.iter_mut().for_each(|a| map_expr(a, f)),
    }
}

fn map_link(l: &mut Link, f: &mut impl FnMut(Value) -> Value) {
    match l {
        Link::Ends(vs) | Link::Jump(_, vs) => vs.rename(f),
        Link::Fork(fork) => {
            map_expr(&mut fork.cond, f);
            fork.values.rename(f);
        }
    }
}

/// Every value slot of a block, in order (defined, consumed or read), set
/// to `f` of its place and value.
fn map_slots(b: &mut Block, mut f: impl FnMut(usize, Value) -> Value) {
    let mut j = 0;
    let mut g = |v: Value| {
        j += 1;
        f(j - 1, v)
    };
    map_link(&mut b.head, &mut g);
    for i in &mut b.body {
        match i {
            Instr::Update { dst, src, e, .. }
            | Instr::Mem {
                dst, src, addr: e, ..
            } => {
                *dst = g(*dst);
                *src = g(*src);
                map_expr(e, &mut g);
            }
            Instr::Flag { dst, src, .. } => {
                *dst = g(*dst);
                *src = g(*src);
            }
            Instr::Swap { dst, src } => {
                dst.0 = g(dst.0);
                dst.1 = g(dst.1);
                src.0 = g(src.0);
                src.1 = g(src.1);
            }
            Instr::Call { args, results, .. } => {
                args.rename(&mut g);
                results.rename(&mut g);
            }
        }
    }
    map_link(&mut b.tail, &mut g);
}

/// Every value slot of a block, in order.
fn slot_values(b: &Block) -> Vec<Value> {
    let mut out = Vec::new();
    map_slots(&mut b.clone(), |_, v| {
        out.push(v);
        v
    });
    out
}

/// `w` renamed to `v` throughout block `b`.
fn rename_in(b: &mut Block, w: Value, v: Value) {
    map_slots(b, |_, s| if s == w { v } else { s });
}

/// The single-block changes of block `k` of the procedure at `proc`: each
/// value slot set to another block's value, a value of its own block, and
/// a fresh one; each of its values renamed throughout it; each
/// instruction removed; each call's procedure and lists changed; each link
/// one value short.
fn changes(m: &Module, proc: Option<usize>, k: usize) -> Vec<Module> {
    let mut out = Vec::new();
    let mut base = m.clone();
    let p = place(&mut base, proc);
    let n = slot_values(&p.blocks[k]).len();
    let len = p.blocks.len();
    let other = (len > 1).then(|| slot_values(&p.blocks[(k + 1) % len])[0]);
    let own = slot_values(&p.blocks[k])[0];
    for j in 0..n {
        for v in [other, Some(own), Some(Value(9999))].into_iter().flatten() {
            let mut c = m.clone();
            let mut changed = false;
            map_slots(
                Arc::make_mut(&mut place(&mut c, proc).blocks[k]),
                |i, s| match i == j && s != v {
                    true => {
                        changed = true;
                        v
                    }
                    false => s,
                },
            );
            if changed {
                out.push(c);
            }
        }
    }
    // each value of the block renamed throughout it: to a fresh value,
    // and to another block's
    let mut values = slot_values(&p.blocks[k]);
    values.sort_unstable();
    values.dedup();
    for w in values {
        for v in [Some(Value(9000 + w.0)), other].into_iter().flatten() {
            let mut c = m.clone();
            rename_in(Arc::make_mut(&mut place(&mut c, proc).blocks[k]), w, v);
            out.push(c);
        }
    }
    for i in 0..p.blocks[k].body.len() {
        let mut c = m.clone();
        Arc::make_mut(&mut place(&mut c, proc).blocks[k])
            .body
            .remove(i);
        out.push(c);
    }
    // each call's procedure out of the table or another one, and its
    // argument and result lists one value short
    for i in 0..p.blocks[k].body.len() {
        for what in 0..4 {
            let mut c = m.clone();
            let procs = c.procs.len();
            if let Instr::Call {
                proc: q,
                args,
                results,
                ..
            } = &mut Arc::make_mut(&mut place(&mut c, proc).blocks[k]).body[i]
            {
                match what {
                    0 => *q = procs,
                    1 => *q = (*q + 1) % procs.max(1),
                    2 => args.edit(|l| _ = l.pop()),
                    _ => results.edit(|l| _ = l.pop()),
                }
                out.push(c);
            }
        }
    }
    for tail in [false, true] {
        let mut c = m.clone();
        let b = Arc::make_mut(&mut place(&mut c, proc).blocks[k]);
        let l = if tail { &mut b.tail } else { &mut b.head };
        match l {
            Link::Ends(vs) | Link::Jump(_, vs) => vs.edit(|l| _ = l.pop()),
            Link::Fork(f) => f.values.edit(|l| _ = l.pop()),
        }
        out.push(c);
    }
    out
}

/// Every single-block change of `m`: the same verdict both ways. Gives the
/// changes checked on the local path, and how many of them passed.
fn every_change(m: &Module, what: &str) -> (usize, usize) {
    let k = kept(m);
    let (mut local, mut ok) = (0, 0);
    let procs: Vec<Option<usize>> = (0..m.procs.len()).map(Some).chain([None]).collect();
    for proc in procs {
        let blocks = match proc {
            Some(i) => m.procs[i].blocks.len(),
            None => m.main.blocks.len(),
        };
        for b in 0..blocks {
            for c in changes(m, proc, b) {
                let (pass, path) = agree(&k, &c, proc, what);
                local += matches!(path, Path::Local(1)) as usize;
                ok += pass as usize;
            }
        }
    }
    (local, ok)
}

#[test]
fn every_single_block_change_of_the_examples_agrees() {
    let (mut local, mut ok) = (0, 0);
    for ex in examples() {
        let (l, o) = every_change(&module(&ex.src), &ex.file);
        local += l;
        ok += o;
    }
    assert!(local > 1000 && ok > 50, "{local} local, {ok} passed");
}

#[test]
fn every_single_block_change_of_generated_programs_agrees() {
    let (mut local, mut ok) = (0, 0);
    for (i, case) in programs(0x1890_0189, 60).iter().enumerate() {
        let (l, o) = every_change(&module(&case.src), &format!("program {i}"));
        local += l;
        ok += o;
    }
    assert!(local > 1000 && ok > 50, "{local} local, {ok} passed");
}

/// The loop example: a table of two procedures, and a loop in `main`.
fn looped() -> Module {
    let ex = examples().into_iter().find(|e| e.file == "sum_loop.rc");
    module(&ex.expect("sum_loop.rc").src)
}

/// The block of `main` with the most instructions.
fn longest(m: &Module) -> usize {
    (0..m.main.blocks.len())
        .max_by_key(|&b| m.main.blocks[b].body.len())
        .expect("blocks")
}

#[test]
fn a_renamed_value_is_local_and_passes() {
    let m = looped();
    let k = kept(&m);
    let b = longest(&m);
    let mut c = m.clone();
    let Some(Instr::Update { dst, .. }) = c.main.blocks[b].body.first().cloned() else {
        panic!("an update first")
    };
    rename_in(Arc::make_mut(&mut c.main.blocks[b]), dst, Value(500));
    assert_eq!(agree(&k, &c, None, "renamed"), (true, Path::Local(1)));
    // unchanged: local, no block rechecked
    assert_eq!(agree(&k, &m, None, "same"), (true, Path::Local(0)));
}

#[test]
fn a_value_defined_in_another_block_is_refused_locally() {
    let m = looped();
    let k = kept(&m);
    let b = longest(&m);
    let other = (b + 1) % m.main.blocks.len();
    let theirs = m.main.blocks[other].head.values().at(0);
    let mut c = m.clone();
    let Some(Instr::Update { dst, .. }) = c.main.blocks[b].body.first().cloned() else {
        panic!("an update first")
    };
    rename_in(Arc::make_mut(&mut c.main.blocks[b]), dst, theirs);
    assert_eq!(agree(&k, &c, None, "twice"), (false, Path::Local(1)));
}

#[test]
fn a_changed_link_arity_is_refused_locally() {
    let m = looped();
    let k = kept(&m);
    let b = longest(&m);
    let mut c = m.clone();
    // the head defines one value more, and the body consumes it
    let blk = Arc::make_mut(&mut c.main.blocks[b]);
    let extra = Value(700);
    match &mut blk.head {
        Link::Ends(vs) | Link::Jump(_, vs) => vs.push(extra),
        Link::Fork(f) => f.values.push(extra),
    }
    blk.body.push(Instr::Update {
        op: recant_mir::ir::UpdateOp::Xor,
        dst: Value(701),
        src: extra,
        e: Expr::Lit(0),
    });
    match &mut blk.tail {
        Link::Ends(vs) | Link::Jump(_, vs) => vs.push(Value(701)),
        Link::Fork(f) => f.values.push(Value(701)),
    }
    assert_eq!(agree(&k, &c, None, "arity"), (false, Path::Local(1)));
}

#[test]
fn a_removed_definition_leaves_the_kept_values() {
    let m = looped();
    let k = kept(&m);
    let b = longest(&m);
    let mut c = m.clone();
    let blk = Arc::make_mut(&mut c.main.blocks[b]);
    let Instr::Update { dst, src, .. } = blk.body.remove(0) else {
        panic!("an update first")
    };
    // the rest of the block reads the value from before it
    rename_in(blk, dst, src);
    assert_eq!(agree(&k, &c, None, "removed"), (true, Path::Local(1)));
    let (Ok(l), _) = k.recheck(&c, None) else {
        panic!("passes")
    };
    let info = l.procs().last().expect("main").1;
    assert!(
        info.lifetimes.iter().all(|b| !b.contains_key(&dst)),
        "the removed value is gone"
    );
    // a use of the removed value is refused
    let mut d = m.clone();
    Arc::make_mut(&mut d.main.blocks[b]).body.remove(0);
    assert_eq!(agree(&k, &d, None, "used"), (false, Path::Local(1)));
}

#[test]
fn each_whole_reason() {
    let m = looped();
    let k = kept(&m);
    let b = longest(&m);
    let whole = |c: &Module, proc: Option<usize>, why: Whole, pass: bool| {
        assert_eq!(
            agree(&k, c, proc, &format!("{why:?}")),
            (pass, Path::Whole(why))
        );
    };
    let mut c = m.clone();
    c.vars.push("c".into());
    whole(&c, None, Whole::Vars, false);
    // another procedure changed, while `main` is named: `unused` given
    // `add`'s blocks, and `add`'s update removed
    let mut c = m.clone();
    c.procs[0] = c.procs[1].clone();
    whole(&c, None, Whole::Others, true);
    let mut c = m.clone();
    Arc::make_mut(&mut c.procs[1].blocks[0]).body.clear();
    whole(&c, None, Whole::Others, false);
    whole(&m, Some(9), Whole::Procs, true);
    let mut c = m.clone();
    c.procs.push(m.main.clone());
    whole(&c, None, Whole::Procs, true);
    let mut c = m.clone();
    c.main.blocks.push(m.main.blocks[b].clone());
    whole(&c, None, Whole::Blocks, false);
    // a jump to another label, or a fork of another region
    let mut c = m.clone();
    let mut jumped = false;
    for blk in c.main.blocks.iter_mut().map(Arc::make_mut) {
        if let (false, Link::Jump(l, _)) = (jumped, &mut blk.tail) {
            *l = Label(l.0 + 1000);
            jumped = true;
        }
    }
    assert!(jumped);
    whole(&c, None, Whole::Shape, false);
    let mut c = m.clone();
    let fork = c
        .main
        .blocks
        .iter_mut()
        .map(Arc::make_mut)
        .find_map(|blk| match &mut blk.head {
            Link::Fork(f) => Some(f),
            _ => None,
        })
        .expect("a loop top");
    fork.region = Region::If;
    whole(&c, None, Whole::Shape, false);
}

/// The first value block `b` of `main` defines, by its head.
fn head_value(m: &Module, b: usize) -> Value {
    m.main.blocks[b].head.values().at(0)
}

/// `w` renamed to `v` throughout block `b` of `main`.
fn rename(m: &mut Module, b: usize, w: Value, v: Value) {
    rename_in(Arc::make_mut(&mut m.main.blocks[b]), w, v);
}

#[test]
fn two_changed_blocks() {
    let m = looped();
    let k = kept(&m);
    let n = m.main.blocks.len();
    let mut pairs = 0;
    for j in 0..n {
        for l in (0..n).filter(|l| *l != j) {
            let (vj, vl) = (head_value(&m, j), head_value(&m, l));
            // a value moves from one block to the other: it passes
            let mut c = m.clone();
            rename(&mut c, j, vj, Value(8000));
            rename(&mut c, l, vl, vj);
            assert_eq!(agree(&k, &c, None, "moved"), (true, Path::Local(2)));
            // both blocks define one new value: it is refused
            let mut c = m.clone();
            rename(&mut c, j, vj, Value(8000));
            rename(&mut c, l, vl, Value(8000));
            assert_eq!(agree(&k, &c, None, "both"), (false, Path::Local(2)));
            // one block takes a third one's value: refused
            let Some(t) = (0..n).find(|t| *t != j && *t != l) else {
                continue;
            };
            let mut c = m.clone();
            rename(&mut c, j, vj, Value(8000));
            rename(&mut c, l, vl, head_value(&m, t));
            let differs = c
                .main
                .blocks
                .iter()
                .zip(&m.main.blocks)
                .filter(|(a, b)| a != b)
                .count();
            assert_eq!(agree(&k, &c, None, "kept"), (false, Path::Local(differs)));
            pairs += 1;
        }
    }
    assert!(pairs >= 6, "{pairs} pairs");
}

/// The next base (`Kept::next`, issue #192): a chain of kept candidates,
/// each renaming the value block `b` of `main` defines first to a fresh
/// one, and each base checked against every single-block change, the old
/// name taken by the next block (it is free) and the new name taken by it
/// (it is not). The base's own module is unchanged (`Local(0)`).
fn chain(m: &Module, what: &str, steps: usize) {
    let mut k = kept(m);
    let mut cur = std::sync::Arc::new(m.clone());
    let n = m.main.blocks.len();
    for step in 0..steps {
        let b = step % n;
        let Some(old) = cur.main.blocks[b].head.values().first() else {
            continue;
        };
        let new = Value(20_000 + step as u32);
        let mut c = (*cur).clone();
        rename(&mut c, b, old, new);
        // every other step, the next block takes the old name too: a
        // value moved between two changed blocks
        let next = (b + 1) % n;
        let moves = step % 2 == 1 && n > 1;
        let theirs = cur.main.blocks[next].head.values().first();
        if let (true, Some(t)) = (moves, theirs) {
            rename(&mut c, next, t, old);
        }
        let c = std::sync::Arc::new(c);
        let (checked, path) = k.recheck(&c, None);
        let want = if moves && theirs.is_some() { 2 } else { 1 };
        assert_eq!(path, Path::Local(want), "{what}: step {step}");
        k = k.next(&checked.expect("a fresh name passes"), c.clone());
        // the next base shares the candidate's module
        assert_eq!(std::sync::Arc::strong_count(&c), 2, "{what}: shared");
        cur = c;
        let what = format!("{what}: step {step}");
        assert_eq!(agree(&k, &cur, None, &what), (true, Path::Local(0)));
        if n > 1
            && !moves
            && let Some(theirs) = cur.main.blocks[next].head.values().first()
        {
            for (name, ok) in [(old, true), (new, false)] {
                let mut p = (*cur).clone();
                rename(&mut p, next, theirs, name);
                let got = agree(&k, &p, None, &what);
                assert_eq!(got, (ok, Path::Local(1)), "{what}: {name:?}");
            }
        }
        for blk in 0..n {
            for c in changes(&cur, None, blk) {
                agree(&k, &c, None, &what);
            }
        }
    }
}

#[test]
fn a_chain_of_kept_candidates_agrees() {
    chain(&looped(), "sum_loop", 6);
    for (i, case) in programs(0x1920_0192, 12).iter().enumerate() {
        chain(&module(&case.src), &format!("program {i}"), 4);
    }
}

#[test]
fn the_next_base_after_a_whole_check_agrees() {
    // a candidate that renames a value of `main` and one of a table
    // procedure is checked whole: every lifetime is new, so the next
    // base's index of each procedure is updated on all of its blocks
    let m = looped();
    let k = kept(&m);
    let b = longest(&m);
    agree(&k, &m, None, "the index built");
    let mut c = m.clone();
    rename(&mut c, b, head_value(&m, b), Value(8200));
    let first = c.procs[0].blocks[0].head.values().at(0);
    rename_in(Arc::make_mut(&mut c.procs[0].blocks[0]), first, Value(8300));
    let c = std::sync::Arc::new(c);
    let (checked, path) = k.recheck(&c, None);
    assert_eq!(path, Path::Whole(Whole::Others));
    let after = k.next(&checked.expect("passes"), c.clone());
    for proc in (0..c.procs.len()).map(Some).chain([None]) {
        let blocks = match proc {
            Some(i) => c.procs[i].blocks.len(),
            None => c.main.blocks.len(),
        };
        for blk in 0..blocks {
            for p in changes(&c, proc, blk) {
                agree(&after, &p, proc, "after whole");
            }
        }
    }
    // the table's procedures keep their indices: a change of one checks
    // the same against the next base as against a fresh one
    let mut c = m.clone();
    let b = longest(&m);
    rename(&mut c, b, head_value(&m, b), Value(8100));
    let c = std::sync::Arc::new(c);
    let (checked, _) = k.recheck(&c, None);
    let next = k.next(&checked.expect("passes"), c.clone());
    for i in 0..c.procs.len() {
        for blk in 0..c.procs[i].blocks.len() {
            for p in changes(&c, Some(i), blk) {
                agree(&next, &p, Some(i), "a table procedure");
            }
        }
    }
}

#[test]
#[should_panic(expected = "`c` checks `m`")]
fn the_next_base_is_the_checked_module() {
    let m = looped();
    let k = kept(&m);
    let c = std::sync::Arc::new(m.clone());
    let (checked, _) = k.recheck(&m, None);
    let _ = k.next(&checked.expect("passes"), c);
}

fn straight(n: usize) -> Module {
    let mut src = String::from("u32 a\nu32 b\nprocedure main\n  skip");
    for _ in 0..n {
        src.push_str(";\n  a += b");
    }
    src.push('\n');
    module(&src)
}

fn main_values(m: &Module) -> usize {
    let c = wf::check(m).expect("well formed");
    c.procs().last().expect("main").1.values
}

#[test]
fn a_procedure_around_the_dense_value_cap_agrees() {
    let v0 = main_values(&straight(0));
    assert_eq!(main_values(&straight(1)), v0 + 1);
    for want in [4095, 4096, 4097, 4098] {
        let m = straight(want - v0);
        assert_eq!(main_values(&m), want);
        let k = kept(&m);
        let b = longest(&m);
        let mut vs = slot_values(&m.main.blocks[b]);
        vs.sort_unstable();
        vs.dedup();
        let max = *vs.last().expect("values");
        let mid = vs[vs.len() / 2];
        for (w, v) in [
            (max, Value(max.0 + 1)),
            (max, Value(1 << 20)),
            (mid, Value(1 << 21)),
        ] {
            let mut c = m.clone();
            rename(&mut c, b, w, v);
            let what = format!("{want} values: {w:?} to {v:?}");
            assert_eq!(agree(&k, &c, None, &what), (true, Path::Local(1)), "{what}");
        }
    }
}
