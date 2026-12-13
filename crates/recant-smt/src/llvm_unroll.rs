//! The checker's own unrolling of an LLVM loop, for the loops the lifter
//! states it unrolled (`recant_lift::Unrolled`: a header and a count `n`).
//! It reads the loop from [`crate::llvm_ir`]'s function and shares no code
//! with the lifter's unrolling (`recant_lift::unroll`), so a mistake in one
//! is not repeated in the other.
//!
//! **The loop** of header `h` is `h` and every block that `h` reaches and
//! that reaches a back edge into `h` (an edge to a block on the path of a
//! depth-first walk from the entry), neither path passing `h`. It must
//! have no edge into it but into `h`. A cycle inside it that does not pass `h` (a loop
//! inside the loop, issue #198) is copied with each iteration: its back
//! edges stay inside copy `j`, so copy `j` of an inner loop is a loop of
//! the unrolled function, which a later statement unrolls (header
//! `<label>~<j>`), or left in place: the bound lemma reads such a
//! self-loop by its summary (`crate::llvm_summary`, #198).
//!
//! **The unrolled function.** Iteration `j` (0 to `n - 1`) is a copy of
//! the loop's blocks, labelled `<label>~<j>`, its values named
//! `<name>~<j>` (the names the lifter's statement uses). Copy 0 of `h` keeps the phi entries of the edges from
//! outside the loop; copy `j + 1` takes those of the back edges of copy
//! `j`; the back edges of copy `n - 1` go to a block of their own whose
//! terminator is [`Term::Beyond`]. An exit block's phi takes one entry per
//! copy of each exiting edge. A loop value read outside the loop other
//! than by an exit phi gets a phi of its own name in the loop's one exit
//! block, which then must have no predecessor outside the loop.
//!
//! The result has no cycle through `h`, so [`crate::llvm_walk`] reads it
//! exactly. Every run of the function that runs the loop at most `n` times
//! each time it enters it is a run of the unrolled function, with the same
//! result; a run that would go on reaches [`Term::Beyond`].

use crate::llvm_ir::{Arg, Blk, Func, Ins, Kind, Phi, Term};
use recant_lift::Unrolled;
use std::collections::{BTreeMap, BTreeSet};

/// `f` with every loop of `stated` unrolled, in order.
pub fn by(f: &Func, stated: &[Unrolled]) -> Result<Func, String> {
    stated
        .iter()
        .try_fold(f.clone(), |g, u| unroll(&g, &u.block, u.times))
}

/// The name of iteration `j`'s copy of block or value `name`: the
/// lifter's convention (`recant_lift::unroll::copy_label`, the names its
/// relation uses), so the checker reads the statement on its own
/// unrolling as it is. Only the names are shared, no unrolling code.
pub fn label(name: &str, j: usize) -> String {
    recant_lift::unroll::copy_label(name, j)
}

/// The labels of the blocks block `b` jumps to.
fn targets(b: &Blk) -> Vec<&String> {
    match &b.term {
        Term::Br(l) => vec![l],
        Term::CondBr(_, t, e) => vec![t, e],
        Term::Ret(_) | Term::Beyond => vec![],
    }
}

/// The blocks reached from `from` along `next`, never entering `stop`.
fn closure(from: Vec<String>, stop: &str, next: &dyn Fn(&str) -> Vec<String>) -> BTreeSet<String> {
    let (mut seen, mut todo) = (BTreeSet::new(), from);
    while let Some(l) = todo.pop() {
        if l != stop && seen.insert(l.clone()) {
            todo.extend(next(&l));
        }
    }
    seen
}

/// `f` with the loop of header `head` unrolled `times` times.
pub fn unroll(f: &Func, head: &str, times: usize) -> Result<Func, String> {
    let blk = |l: &str| f.blocks.iter().find(|b| b.label == l);
    let succ = |l: &str| -> Vec<String> {
        blk(l).map_or_else(Vec::new, |b| targets(b).into_iter().cloned().collect())
    };
    let pred = |l: &str| -> Vec<String> {
        f.blocks
            .iter()
            .filter(|b| targets(b).iter().any(|t| *t == l))
            .map(|b| b.label.clone())
            .collect()
    };
    let h = f
        .blocks
        .iter()
        .position(|b| b.label == head)
        .ok_or(format!("no block %{head} to unroll"))?;
    let down = closure(succ(head), head, &succ);
    let latches = crate::llvm_store_loop::back_edges(f)?
        .into_iter()
        .filter(|(_, t)| *t == h)
        .map(|(b, _)| f.blocks[b].label.clone())
        .collect();
    let up = closure(latches, head, &pred);
    let mut body: BTreeSet<String> = down.intersection(&up).cloned().collect();
    if !pred(head).iter().any(|p| p == head || body.contains(p)) {
        return Err(format!("%{head} is no loop header"));
    }
    body.insert(head.to_string());
    for l in body.iter().filter(|l| *l != head) {
        if let Some(p) = pred(l).into_iter().find(|p| !body.contains(p)) {
            return Err(format!("%{l} of the loop at %{head} is entered from %{p}"));
        }
    }
    if times == 0 {
        return Err(format!("the loop at %{head} is unrolled 0 times"));
    }
    let tag = |x: &str, j: usize| label(x, j);
    let beyond = format!("{head}~beyond");
    let taken: BTreeSet<&str> = f.blocks.iter().map(|b| b.label.as_str()).collect();
    if body
        .iter()
        .flat_map(|l| (0..times).map(move |j| tag(l, j)))
        .chain([beyond.clone()])
        .any(|l| taken.contains(l.as_str()))
    {
        return Err(format!("an unrolled label of %{head} is taken"));
    }
    // the loop's values and their widths
    let mut defs: BTreeMap<String, u32> = BTreeMap::new();
    for b in f.blocks.iter().filter(|b| body.contains(&b.label)) {
        defs.extend(b.phis.iter().map(|p| (p.name.clone(), p.width)));
        defs.extend(
            b.insts
                .iter()
                .filter_map(|i| i.name.clone().map(|n| (n, i.width))),
        );
    }
    let names: BTreeSet<&str> = f
        .blocks
        .iter()
        .flat_map(|b| {
            b.phis
                .iter()
                .map(|p| p.name.as_str())
                .chain(b.insts.iter().filter_map(|i| i.name.as_deref()))
        })
        .collect();
    if defs
        .keys()
        .flat_map(|n| (0..times).map(move |j| tag(n, j)))
        .any(|v| names.contains(v.as_str()))
    {
        return Err(format!("an unrolled value name of %{head} is taken"));
    }
    let arg_in = |a: &Arg, j: usize| match a {
        Arg::Local(n) if defs.contains_key(n) => Arg::Local(tag(n, j)),
        a => a.clone(),
    };
    let to_in = |t: &str, j: usize| match (t == head, body.contains(t)) {
        (true, _) if j + 1 < times => tag(t, j + 1),
        (true, _) => beyond.clone(),
        (false, true) => tag(t, j),
        (false, false) => t.to_string(),
    };
    let mut out = Vec::new();
    let mut read_after = BTreeSet::new();
    let exits: BTreeSet<String> = body
        .iter()
        .flat_map(|l| succ(l))
        .filter(|t| !body.contains(t))
        .collect();
    for b in &f.blocks {
        if b.label == head {
            for j in 0..times {
                for l in &body {
                    let src = blk(l).ok_or(format!("no block %{l}"))?;
                    out.push(copy_of(src, j, head, &body, &arg_in, &to_in, &tag));
                }
            }
            out.push(Blk {
                label: beyond.clone(),
                phis: Vec::new(),
                insts: Vec::new(),
                term: Term::Beyond,
            });
            continue;
        }
        if body.contains(&b.label) {
            continue;
        }
        let mut c = b.clone();
        for p in &mut c.phis {
            let mut incoming = Vec::new();
            for (a, from) in &p.incoming {
                match body.contains(from) {
                    true => incoming.extend((0..times).map(|j| (arg_in(a, j), tag(from, j)))),
                    false => {
                        note(a, &defs, &mut read_after);
                        incoming.push((a.clone(), from.clone()));
                    }
                }
            }
            p.incoming = incoming;
        }
        for i in &c.insts {
            for a in args(&i.kind) {
                note(a, &defs, &mut read_after);
            }
        }
        c.term = match &b.term {
            Term::Br(t) => Term::Br(entry(t, head, &tag)),
            Term::CondBr(x, t, e) => {
                note(x, &defs, &mut read_after);
                Term::CondBr(x.clone(), entry(t, head, &tag), entry(e, head, &tag))
            }
            Term::Ret(xs) => {
                xs.iter().for_each(|x| note(x, &defs, &mut read_after));
                Term::Ret(xs.clone())
            }
            Term::Beyond => Term::Beyond,
        };
        out.push(c);
    }
    if !read_after.is_empty() {
        let [exit] = exits.iter().collect::<Vec<_>>()[..] else {
            return Err(format!(
                "values of the loop at %{head} are read after it, and it has {} exit blocks",
                exits.len()
            ));
        };
        let from = pred(exit);
        if let Some(p) = from.iter().find(|p| !body.contains(*p)) {
            return Err(format!(
                "values of the loop at %{head} are read after its exit %{exit}, which %{p} enters too"
            ));
        }
        let x = out
            .iter_mut()
            .find(|b| &b.label == exit)
            .ok_or(format!("no exit block %{exit}"))?;
        for v in read_after.iter().rev() {
            let incoming = from
                .iter()
                .flat_map(|p| (0..times).map(move |j| (Arg::Local(tag(v, j)), tag(p, j))))
                .collect();
            x.phis.insert(
                0,
                Phi {
                    name: v.clone(),
                    width: defs[v],
                    incoming,
                },
            );
        }
    }
    Ok(Func {
        blocks: out,
        ..f.clone()
    })
}

/// `t`, or copy 0 of the header when `t` is the header (an entry edge).
fn entry(t: &str, head: &str, tag: &dyn Fn(&str, usize) -> String) -> String {
    match t == head {
        true => tag(t, 0),
        false => t.to_string(),
    }
}

/// Record `a` when it is a value of the loop.
fn note(a: &Arg, defs: &BTreeMap<String, u32>, out: &mut BTreeSet<String>) {
    if let Arg::Local(n) = a
        && defs.contains_key(n)
    {
        out.insert(n.clone());
    }
}

/// The operands of an instruction.
pub(crate) fn args(k: &Kind) -> Vec<&Arg> {
    match k {
        Kind::Bin { a, b, .. } | Kind::Icmp { a, b, .. } => vec![a, b],
        Kind::Select(c, a, b) => vec![c, a, b],
        Kind::Cast { a, .. } | Kind::Freeze(a) | Kind::Assume(a) => vec![a],
        Kind::NoPanic { c, .. } => vec![c],
        Kind::Load { idx, .. } => vec![idx],
        Kind::Store { idx, val, .. } => vec![idx, val],
        Kind::Intrinsic(_, xs) => xs.iter().map(|(a, _)| a).collect(),
        Kind::Call(_, xs) => xs.iter().map(|(_, a)| a).collect(),
    }
}

/// An instruction kind with each operand renamed by `r`.
fn renamed(k: &Kind, r: &dyn Fn(&Arg) -> Arg) -> Kind {
    match k {
        Kind::Bin { op, flags, a, b } => Kind::Bin {
            op: op.clone(),
            flags: flags.clone(),
            a: r(a),
            b: r(b),
        },
        Kind::Icmp {
            pred,
            samesign,
            w,
            a,
            b,
        } => Kind::Icmp {
            pred: pred.clone(),
            samesign: *samesign,
            w: *w,
            a: r(a),
            b: r(b),
        },
        Kind::Select(c, a, b) => Kind::Select(r(c), r(a), r(b)),
        Kind::Cast { op, flags, from, a } => Kind::Cast {
            op: op.clone(),
            flags: flags.clone(),
            from: *from,
            a: r(a),
        },
        Kind::Freeze(a) => Kind::Freeze(r(a)),
        Kind::Intrinsic(n, xs) => {
            Kind::Intrinsic(n.clone(), xs.iter().map(|(a, g)| (r(a), *g)).collect())
        }
        Kind::Call(f, xs) => Kind::Call(f.clone(), xs.iter().map(|(w, a)| (*w, r(a))).collect()),
        Kind::Assume(a) => Kind::Assume(r(a)),
        Kind::NoPanic { c, on, callee } => Kind::NoPanic {
            c: r(c),
            on: *on,
            callee: callee.clone(),
        },
        Kind::Load {
            array,
            off,
            base,
            len,
            idx,
            from,
        } => Kind::Load {
            array: *array,
            off: *off,
            base: *base,
            len: *len,
            idx: r(idx),
            from: *from,
        },
        Kind::Store {
            array,
            off,
            base,
            len,
            idx,
            from,
            val,
        } => Kind::Store {
            array: *array,
            off: *off,
            base: *base,
            len: *len,
            idx: r(idx),
            from: *from,
            val: r(val),
        },
    }
}

/// Iteration `j`'s copy of loop block `b`.
fn copy_of(
    b: &Blk,
    j: usize,
    head: &str,
    body: &BTreeSet<String>,
    arg_in: &dyn Fn(&Arg, usize) -> Arg,
    to_in: &dyn Fn(&str, usize) -> String,
    tag: &dyn Fn(&str, usize) -> String,
) -> Blk {
    let phis = b
        .phis
        .iter()
        .map(|p| {
            let incoming = p
                .incoming
                .iter()
                .filter_map(|(a, from)| {
                    let back = body.contains(from);
                    match (b.label == head, back) {
                        (true, false) if j == 0 => Some((a.clone(), from.clone())),
                        (true, true) if j > 0 => Some((arg_in(a, j - 1), tag(from, j - 1))),
                        (true, _) => None,
                        (false, _) => Some((arg_in(a, j), tag(from, j))),
                    }
                })
                .collect();
            Phi {
                name: tag(&p.name, j),
                width: p.width,
                incoming,
            }
        })
        .collect();
    let insts = b
        .insts
        .iter()
        .map(|i| Ins {
            name: i.name.as_ref().map(|n| tag(n, j)),
            width: i.width,
            kind: renamed(&i.kind, &|a| arg_in(a, j)),
        })
        .collect();
    let term = match &b.term {
        Term::Br(t) => Term::Br(to_in(t, j)),
        Term::CondBr(c, t, e) => Term::CondBr(arg_in(c, j), to_in(t, j), to_in(e, j)),
        Term::Ret(xs) => Term::Ret(xs.iter().map(|a| arg_in(a, j)).collect()),
        Term::Beyond => Term::Beyond,
    };
    Blk {
        label: tag(&b.label, j),
        phis,
        insts,
        term,
    }
}
