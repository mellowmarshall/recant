//! Loops that the in-place lift (`crate::inplace`) does not take: a loop of
//! more than one block, or one whose next value is not an in-place update
//! of it. With a fixed store and no history stack, such a loop is lifted
//! only when the lifter can state a bound `n` on its iterations
//! (`crate::bound`): it is unrolled `n` times into acyclic code, Bennett
//! per iteration (each iteration's values get ancillas of their own, all
//! cleared by `inv(C)`), and the walk structures that code like any other.
//! Where iteration `n + 1` would start, the unrolled code has a block that
//! stops the run with `SAssert` ([`Term::Stop`]): a run that needs more
//! iterations than the bound stops, and never gives a wrong word.
//!
//! **What the lifter states.** For each unrolled loop, its LLVM header and
//! `n` ([`Unrolled`], [`crate::Lifted::unrolled`]). Each iteration's code
//! starts with a mark, the one-iteration loop `from k == 0 do k += 1 loop
//! skip until 1` (a counter of its own), where the lifter states the
//! relation (`crate::relation::Header`, its `iteration` set). recant-smt's
//! lift certificates unroll the LLVM function by the statement, on their
//! own reading of the IR, cut it at each iteration's copy of the header,
//! and prove that no run that meets the preconditions reaches iteration
//! `n + 1` (so the stop is never reached), and that the lifted program
//! then gives the LLVM result. In the relation, the values of iteration
//! `j` are named `%v~j`, as here.
//!
//! **The copies.** Copy `j` of loop block `b` is the block `b~j`; each
//! value `%v` the loop defines is `%v~j` there. The header's copy 0 keeps
//! the phis' entry edges, copy `j + 1` takes the back edges of copy `j`;
//! the back edges of the last copy go to the stop block `h~stop`. A phi of
//! an exit block gets one entry per copy. A loop value read after the loop
//! other than by an exit phi gets a phi of its own name in the loop's one
//! exit block (LLVM's loop-closed form), with an entry per copy of each
//! exiting edge, and `undef` from the blocks outside the loop (which no
//! read of the value can follow).
//!
//! **Nested loops.** A loop with a loop inside it is unrolled first, the
//! outermost first ([`outermost`]): copy `j` of the inner loop is then a
//! loop of the unrolled function, with header `b~j`, and the lifter lifts
//! it in place or unrolls it in turn, by its own statement (copy `i` of
//! its blocks is `b~j~i`). recant-smt's structural check takes both (#198). Each unrolled loop, inner copies among them, is
//! one [`Unrolled`] statement, in the order the lifter unrolled them, so
//! the checker unrolls in that order, and each emitted loop has one header
//! relation (`crate::relation`).
//!
//! **Refused:** a loop entered other than by its header
//! ([`Error::Unstructured`]).

use crate::error::Error;
use crate::llvm::{Block, Function, Operand, Phi, Term};
use std::collections::{BTreeSet, HashMap};

/// An unrolled loop, as the lifter states it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unrolled {
    /// The LLVM loop header (the block its back edges go to).
    pub block: String,
    /// The iterations unrolled: no run may need more.
    pub times: usize,
    /// The per-step facts the bound rule proposes, if any.
    pub steps: Option<crate::bound::Steps>,
}

/// A natural loop of the function.
#[derive(Clone, Debug)]
pub(crate) struct Loop {
    /// Its header.
    pub(crate) header: usize,
    /// Its blocks, the header among them.
    pub(crate) blocks: BTreeSet<usize>,
    /// The blocks whose edges go back to the header.
    pub(crate) latches: Vec<usize>,
}

fn unstructured(f: &Function, msg: String) -> Error {
    Error::Unstructured {
        func: f.name.clone(),
        msg,
    }
}

/// The successors of each block, by index.
pub(crate) fn successors(f: &Function) -> Result<Vec<Vec<usize>>, Error> {
    let index: HashMap<&str, usize> = f
        .blocks
        .iter()
        .enumerate()
        .map(|(i, b)| (b.label.as_str(), i))
        .collect();
    f.blocks
        .iter()
        .map(|b| {
            b.succs()
                .into_iter()
                .map(|l| {
                    index
                        .get(l)
                        .copied()
                        .ok_or_else(|| unstructured(f, format!("jump to a missing label `%{l}`")))
                })
                .collect()
        })
        .collect()
}

/// The loops of `f` (each edge to a block on the depth-first path from
/// the entry is a back edge; its target is a header), or why they are
/// refused.
pub(crate) fn loops(f: &Function) -> Result<Vec<Loop>, Error> {
    let succ = successors(f)?;
    let n = f.blocks.len();
    let mut preds = vec![Vec::new(); n];
    for (b, s) in succ.iter().enumerate() {
        for &t in s {
            preds[t].push(b);
        }
    }
    let mut latches: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut state = vec![0u8; n]; // 0 new, 1 on the path, 2 done
    let mut stack = vec![(0usize, 0usize)];
    if n > 0 {
        state[0] = 1;
    }
    while let Some(&mut (v, ref mut k)) = stack.last_mut() {
        if let Some(&w) = succ[v].get(*k) {
            *k += 1;
            match state[w] {
                1 => latches[w].push(v),
                0 => {
                    state[w] = 1;
                    stack.push((w, 0));
                }
                _ => {}
            }
        } else {
            state[v] = 2;
            stack.pop();
        }
    }
    let mut out = Vec::new();
    for (h, ls) in latches
        .into_iter()
        .enumerate()
        .filter(|(_, l)| !l.is_empty())
    {
        let mut blocks = BTreeSet::from([h]);
        let mut todo = ls.clone();
        while let Some(b) = todo.pop() {
            if blocks.insert(b) {
                todo.extend(preds[b].iter().copied());
            }
        }
        for &b in blocks.iter().filter(|&&b| b != h) {
            if let Some(&p) = preds[b].iter().find(|p| !blocks.contains(p)) {
                return Err(unstructured(
                    f,
                    format!(
                        "a loop entered other than by its header (`%{}` from `%{}`, outside the loop at `%{}`)",
                        f.blocks[b].label, f.blocks[p].label, f.blocks[h].label
                    ),
                ));
            }
        }
        out.push(Loop {
            header: h,
            blocks,
            latches: ls,
        });
    }
    Ok(out)
}

/// The loop of `f` whose header is `label`.
pub(crate) fn find(f: &Function, label: &str) -> Result<Loop, Error> {
    loops(f)?
        .into_iter()
        .find(|l| f.blocks[l.header].label == label)
        .ok_or_else(|| Error::Internal(format!("no loop at `%{label}`")))
}

/// The name of copy `j` of block or value `label`: `<label>~<j>`. The
/// relation names an unrolled iteration's values so, and recant-smt's
/// unrolling names its copies so (one convention, written once).
pub fn copy_label(label: &str, j: usize) -> String {
    format!("{label}~{j}")
}

/// `f` with loop `lp` unrolled `times` times (module docs).
pub(crate) fn unroll(f: &Function, lp: &Loop, times: usize) -> Result<Function, Error> {
    let label = |b: usize| f.blocks[b].label.clone();
    let copy = |b: usize, j: usize| copy_label(&label(b), j);
    let stop = format!("{}~stop", label(lp.header));
    let index: HashMap<&str, usize> = f
        .blocks
        .iter()
        .enumerate()
        .map(|(b, blk)| (blk.label.as_str(), b))
        .collect();
    if f.blocks.iter().any(|b| b.label.contains('~')) {
        let mut fresh = (0..times)
            .flat_map(|j| lp.blocks.iter().map(move |&b| copy(b, j)))
            .chain([stop.clone()]);
        if let Some(l) = fresh.find(|l| index.contains_key(l.as_str())) {
            return Err(unstructured(
                f,
                format!("the unrolled label `%{l}` is taken"),
            ));
        }
    }
    let mut defs: HashMap<String, (u32, usize)> = HashMap::new();
    for &b in &lp.blocks {
        let blk = &f.blocks[b];
        defs.extend(blk.phis.iter().map(|p| (p.name.clone(), (p.width, p.line))));
        defs.extend(
            blk.insts
                .iter()
                .map(|i| (i.name.clone(), (i.width, i.line))),
        );
    }
    if f.blocks.iter().any(|b| {
        b.phis.iter().any(|p| p.name.contains('~')) || b.insts.iter().any(|i| i.name.contains('~'))
    }) {
        let names: std::collections::HashSet<&str> = f
            .blocks
            .iter()
            .flat_map(|b| {
                b.phis
                    .iter()
                    .map(|p| p.name.as_str())
                    .chain(b.insts.iter().map(|i| i.name.as_str()))
            })
            .collect();
        if let Some(v) = defs
            .keys()
            .flat_map(|n| (0..times).map(move |j| copy_label(n, j)))
            .find(|v| names.contains(v.as_str()))
        {
            return Err(unstructured(
                f,
                format!("the unrolled value `%{v}` is taken"),
            ));
        }
    }
    let ren = |o: &Operand, j: usize| match o {
        Operand::Local(n) if defs.contains_key(n) => Operand::Local(format!("{n}~{j}")),
        o => o.clone(),
    };
    let inside = |l: &str| index.get(l).is_some_and(|b| lp.blocks.contains(b));
    // loop values read after the loop other than by an exit phi's loop edge
    let mut escapes = BTreeSet::new();
    let mut exits = BTreeSet::new();
    for (b, blk) in f.blocks.iter().enumerate() {
        if lp.blocks.contains(&b) {
            exits.extend(
                blk.succs()
                    .into_iter()
                    .filter(|l| !inside(l))
                    .map(|l| index[l]),
            );
            continue;
        }
        for p in &blk.phis {
            for (o, from) in &p.incoming {
                if let Operand::Local(n) = o
                    && defs.contains_key(n)
                    && !inside(from)
                {
                    escapes.insert(n.clone());
                }
            }
        }
        let mut reads: Vec<&Operand> = blk.insts.iter().flat_map(|i| i.op.operands()).collect();
        match &blk.term {
            Term::CondBr(c, _, _) => reads.push(c),
            Term::Ret(vs) => reads.extend(vs),
            Term::Br(_) | Term::Stop => {}
        }
        for o in reads {
            if let Operand::Local(n) = o
                && defs.contains_key(n)
            {
                escapes.insert(n.clone());
            }
        }
    }
    let exit = match (exits.len(), escapes.is_empty()) {
        (1, _) => exits.first().copied(),
        (_, true) => None,
        _ => {
            return Err(unstructured(
                f,
                format!(
                    "a value of the loop at `%{}` is read after it, and the loop has more than one exit block",
                    label(lp.header)
                ),
            ));
        }
    };
    let mut blocks = Vec::new();
    for (b, blk) in f.blocks.iter().enumerate() {
        if b == lp.header {
            for j in 0..times {
                for &c in &lp.blocks {
                    blocks.push(copied(f, lp, &index, (c, j, times), &ren, &stop));
                }
            }
            blocks.push(Block {
                label: stop.clone(),
                phis: Vec::new(),
                insts: Vec::new(),
                term: Term::Stop,
                term_line: blk.term_line,
            });
            continue;
        }
        if lp.blocks.contains(&b) {
            continue;
        }
        let mut out = blk.clone();
        // the entry edges go to the header's copy 0
        let head = label(lp.header);
        let entry = |l: &mut String| {
            if *l == head {
                *l = copy(lp.header, 0);
            }
        };
        match &mut out.term {
            Term::Br(l) => entry(l),
            Term::CondBr(_, t, e) => {
                entry(t);
                entry(e);
            }
            Term::Ret(_) | Term::Stop => {}
        }
        for p in &mut out.phis {
            p.incoming = p
                .incoming
                .iter()
                .flat_map(|(o, from)| match inside(from) {
                    true => (0..times)
                        .map(|j| (ren(o, j), copy(index[from.as_str()], j)))
                        .collect(),
                    false => vec![(o.clone(), from.clone())],
                })
                .collect();
        }
        if Some(b) == exit && !escapes.is_empty() {
            let mut exit_preds: Vec<usize> = (0..f.blocks.len())
                .filter(|&p| f.blocks[p].succs().contains(&f.blocks[b].label.as_str()))
                .collect();
            exit_preds.dedup();
            let closed = escapes.iter().map(|v| {
                let (width, line) = defs[v];
                let incoming = exit_preds
                    .iter()
                    .copied()
                    .flat_map(|p| match lp.blocks.contains(&p) {
                        true => (0..times)
                            .map(|j| (Operand::Local(format!("{v}~{j}")), copy(p, j)))
                            .collect(),
                        false => vec![(Operand::Undef, label(p))],
                    })
                    .collect();
                Phi {
                    name: v.clone(),
                    width,
                    incoming,
                    line,
                }
            });
            out.phis.splice(0..0, closed);
        }
        blocks.push(out);
    }
    Ok(Function {
        blocks,
        ..f.clone()
    })
}

/// Copy `j` of loop block `b`.
fn copied(
    f: &Function,
    lp: &Loop,
    index: &HashMap<&str, usize>,
    (b, j, times): (usize, usize, usize),
    ren: &dyn Fn(&Operand, usize) -> Operand,
    stop: &str,
) -> Block {
    let blk = &f.blocks[b];
    let at = |l: &str| index.get(l).copied();
    let target = |l: &str| match at(l) {
        Some(t) if t == lp.header && j + 1 < times => format!("{l}~{}", j + 1),
        Some(t) if t == lp.header => stop.to_string(),
        Some(t) if lp.blocks.contains(&t) => format!("{l}~{j}"),
        _ => l.to_string(),
    };
    let phis = blk
        .phis
        .iter()
        .map(|p| {
            let from_loop = |l: &str| at(l).is_some_and(|x| lp.blocks.contains(&x));
            let incoming = p
                .incoming
                .iter()
                .filter_map(|(o, from)| match (b == lp.header, from_loop(from), j) {
                    // the header: copy 0 keeps the entry edges, copy j the
                    // back edges of copy j - 1
                    (true, false, 0) => Some((o.clone(), from.clone())),
                    (true, true, j) if j > 0 => Some((ren(o, j - 1), format!("{from}~{}", j - 1))),
                    (true, _, _) => None,
                    (false, _, j) => Some((ren(o, j), format!("{from}~{j}"))),
                })
                .collect();
            Phi {
                name: format!("{}~{j}", p.name),
                incoming,
                ..p.clone()
            }
        })
        .collect();
    let insts = blk
        .insts
        .iter()
        .map(|i| {
            let mut i = i.clone();
            i.name = format!("{}~{j}", i.name);
            rename_op(&mut i.op, &|o| ren(o, j));
            i
        })
        .collect();
    let term = match &blk.term {
        Term::Br(l) => Term::Br(target(l)),
        Term::CondBr(c, t, e) => Term::CondBr(ren(c, j), target(t), target(e)),
        Term::Ret(vs) => Term::Ret(vs.iter().map(|v| ren(v, j)).collect()),
        Term::Stop => Term::Stop,
    };
    Block {
        label: format!("{}~{j}", blk.label),
        phis,
        insts,
        term,
        term_line: blk.term_line,
    }
}

/// Each operand of `op` renamed by `ren`.
fn rename_op(op: &mut crate::llvm::Op, ren: &dyn Fn(&Operand) -> Operand) {
    use crate::llvm::Op;
    match op {
        Op::Bin(_, a, b) | Op::Icmp(_, a, b) | Op::Div(_, a, b) => {
            *a = ren(a);
            *b = ren(b);
        }
        Op::Select(c, a, b) => {
            *c = ren(c);
            *a = ren(a);
            *b = ren(b);
        }
        Op::Zext(a) | Op::Sext(a) | Op::Trunc(a) | Op::Freeze(a) | Op::Load(_, _, a) => *a = ren(a),
        Op::Store(_, _, x, v) => {
            *x = ren(x);
            *v = ren(v);
        }
        Op::Intrinsic(_, args) | Op::Call(_, args) => args.iter_mut().for_each(|a| *a = ren(a)),
    }
}

/// The next loop the walk must unroll: a loop of more than one block
/// that no other loop holds (its inner loops come after it, as loops of
/// the unrolled function), the store loops kept as loops (`keep`, by
/// header, `crate::store_loop`) aside: a loop inside one is unrolled.
pub(crate) fn outermost(f: &Function, keep: &BTreeSet<String>) -> Result<Option<Loop>, Error> {
    let all = loops(f)?;
    let kept = |l: &Loop| keep.contains(&f.blocks[l.header].label);
    Ok(all
        .iter()
        .find(|l| {
            l.blocks.len() > 1
                && !kept(l)
                && !all
                    .iter()
                    .any(|o| o.header != l.header && !kept(o) && o.blocks.contains(&l.header))
        })
        .cloned())
}

/// The LLVM block that block `label` of an unrolled function copies: the
/// label up to its first `~` (an LLVM label has none, `unroll` refuses a
/// taken one).
pub(crate) fn original(label: &str) -> &str {
    label.split('~').next().unwrap_or(label)
}

/// The labels of `lp`'s latches, for messages.
pub(crate) fn latch_label(f: &Function, lp: &Loop) -> String {
    lp.latches
        .first()
        .map(|&b| f.blocks[b].label.clone())
        .unwrap_or_default()
}
