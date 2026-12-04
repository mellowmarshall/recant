//! The four-word groups a lift certificate may run as their effect
//! ([`crate::rmir_wide`], #1227), read from the checker's own reading:
//! each group's 32-bit lines, the values they read from outside (its
//! inputs) and the values they give to the rest of the function (its
//! outputs), and the reading with each output an uninterpreted function
//! of the inputs it reads. Trusted code.
//!
//! A group is planned only when its lines ([`crate::llvm_wide128::names`])
//! are one run of one block and each is **total**: from operands that are
//! not poison it gives no poison, and from poison operands it gives
//! poison (no flag, no `select`, a shift by a constant below the width,
//! `fshl`/`fshr` with no `range`), or a `freeze`. So an output's bits are
//! a function of the inputs' bits, and an output that reads no `freeze`
//! is poison exactly when an input it reads is: the poison of an
//! uninterpreted call of those inputs ([`crate::llvm_bv`]'s `Kind::Call`).
//! An output `freeze a` of a line `a` that only it reads and that reads no
//! `freeze` is never poison: `a` becomes the call, and the output stays
//! its `freeze`. Any other output is not planned.

use crate::llvm_ir::{Arg, Func, Ins, Kind, Term};
use crate::llvm_unroll::args;
use crate::llvm_wide128::Op;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

/// An output of a group: a value its lines define that the function reads
/// outside them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Out {
    /// The value.
    pub(crate) name: String,
    /// Its width.
    pub(crate) width: u32,
    /// Its function's symbol ([`crate::llvm_scall::uf`] names it).
    pub(crate) uf: String,
    /// The inputs it reads, by index, in order.
    pub(crate) deps: Vec<usize>,
    /// The line that becomes the call: the output's own, or the line its
    /// `freeze` reads.
    pub(crate) line: String,
}

/// A group's lines in the reading.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Part {
    /// The block.
    pub(crate) block: usize,
    /// The lines, instruction indexes of the block.
    pub(crate) lines: Range<usize>,
    /// The values the lines read from outside, with their widths.
    pub(crate) ins: Vec<(String, u32)>,
    /// The outputs.
    pub(crate) outs: Vec<Out>,
}

/// Is `i` total (the module documentation)?
fn total(i: &Ins) -> bool {
    let below = |a: &Arg| matches!(a, Arg::Int(k) if *k < u64::from(i.width));
    let fine = args(&i.kind)
        .iter()
        .all(|a| matches!(a, Arg::Local(_) | Arg::Int(_)));
    fine && match &i.kind {
        Kind::Bin { op, flags, b, .. } if flags.is_empty() => match op.as_str() {
            "add" | "sub" | "mul" | "and" | "or" | "xor" => true,
            "shl" | "lshr" | "ashr" => below(b),
            _ => false,
        },
        Kind::Icmp { samesign, .. } => !samesign,
        Kind::Freeze(_) => true,
        Kind::Cast { op, flags, .. } => {
            flags.is_empty() && matches!(op.as_str(), "zext" | "sext" | "trunc")
        }
        Kind::Intrinsic(name, xs) => {
            matches!(name.as_str(), "fshl" | "fshr") && xs.iter().all(|(_, r)| r.is_none())
        }
        _ => false,
    }
}

/// The width of each value of `f`.
fn widths(f: &Func) -> HashMap<&str, u32> {
    let params = f.params.iter().map(|p| (p.name.as_str(), p.width));
    let blocks = f.blocks.iter().flat_map(|b| {
        let phis = b.phis.iter().map(|p| (p.name.as_str(), p.width));
        phis.chain(
            b.insts
                .iter()
                .filter_map(|i| Some((i.name.as_deref()?, i.width))),
        )
    });
    params.chain(blocks).collect()
}

/// The values `f` reads outside the lines `at` of block `b`.
fn read_outside(f: &Func, b: usize, at: &Range<usize>) -> HashSet<String> {
    let mut out = HashSet::new();
    let mut take = |a: &Arg| {
        if let Arg::Local(n) = a {
            out.insert(n.clone());
        }
    };
    for (j, blk) in f.blocks.iter().enumerate() {
        for p in &blk.phis {
            p.incoming.iter().for_each(|(a, _)| take(a));
        }
        for (k, i) in blk.insts.iter().enumerate() {
            if j != b || !at.contains(&k) {
                args(&i.kind).into_iter().for_each(&mut take);
            }
        }
        match &blk.term {
            Term::CondBr(c, ..) => take(c),
            Term::Ret(xs) => xs.iter().for_each(&mut take),
            Term::Br(_) | Term::Beyond => {}
        }
    }
    out
}

/// The part of group `gi` of `f`, or `None` when it is not planned.
fn part(f: &Func, gi: usize, taken: &HashSet<String>) -> Option<Part> {
    let g = &f.wide[gi];
    if matches!(g.op, Op::Load | Op::Store | Op::Param) {
        return None;
    }
    let names: HashSet<String> = crate::llvm_wide128::names(g).into_iter().collect();
    let named = |i: &Ins| i.name.as_ref().is_some_and(|n| names.contains(n));
    let block = f.blocks.iter().position(|b| b.insts.iter().any(named))?;
    let insts = &f.blocks[block].insts;
    let start = insts.iter().position(named)?;
    let lines = start..start + names.len();
    let run = insts.get(lines.clone())?;
    if !run.iter().all(|i| named(i) && total(i)) {
        return None;
    }
    let width = widths(f);
    let mut ins: Vec<(String, u32)> = Vec::new();
    // each line's inputs, and whether a `freeze` is between them
    let mut deps: HashMap<&str, (Vec<usize>, bool)> = HashMap::new();
    let mut uses: HashMap<&str, usize> = HashMap::new();
    for i in run {
        let mut mine = Vec::new();
        let mut frozen = matches!(i.kind, Kind::Freeze(_));
        for a in args(&i.kind) {
            let Arg::Local(n) = a else { continue };
            *uses.entry(n.as_str()).or_default() += 1;
            match deps.get(n.as_str()) {
                Some((d, z)) => {
                    mine.extend(d.iter().copied());
                    frozen |= z;
                }
                None => {
                    let w = *width.get(n.as_str()).filter(|w| **w <= 32)?;
                    let k = match ins.iter().position(|(m, _)| m == n) {
                        Some(k) => k,
                        None => {
                            ins.push((n.clone(), w));
                            ins.len() - 1
                        }
                    };
                    mine.push(k);
                }
            }
        }
        mine.sort_unstable();
        mine.dedup();
        deps.insert(i.name.as_deref()?, (mine, frozen));
    }
    let read = read_outside(f, block, &lines);
    // the line that becomes an output's call (the module documentation)
    let line = |i: &Ins, n: &String| match (&i.kind, &deps[n.as_str()].1) {
        (_, false) => Some(n.clone()),
        (Kind::Freeze(Arg::Local(a)), true) => {
            let once = uses.get(a.as_str()) == Some(&1) && !read.contains(a);
            deps.get(a.as_str())
                .filter(|(_, z)| !z && once)
                .map(|_| a.clone())
        }
        _ => None,
    };
    let outs: Vec<Out> = run
        .iter()
        .filter_map(|i| {
            i.name
                .as_ref()
                .filter(|n| read.contains(*n))
                .map(|n| (i, n))
        })
        .filter_map(|(i, n)| Some((i, n, line(i, n)?)))
        .enumerate()
        .map(|(oi, (i, n, line))| Out {
            name: n.clone(),
            width: i.width,
            uf: format!("wide128.{gi}.{oi}"),
            deps: deps[n.as_str()].0.clone(),
            line,
        })
        .collect();
    let fresh = outs
        .iter()
        .all(|o| !taken.contains(&crate::llvm_scall::uf(&o.uf)));
    (fresh && !outs.is_empty()).then_some(Part {
        block,
        lines,
        ins,
        outs,
    })
}

/// The planned parts of `f`, by group (`None`: not planned).
pub(crate) fn parts(f: &Func) -> Vec<Option<Part>> {
    let taken: HashSet<String> = crate::llvm_scall::called(f)
        .iter()
        .map(|g| crate::llvm_scall::uf(g))
        .collect();
    (0..f.wide.len()).map(|gi| part(f, gi, &taken)).collect()
}

/// `f` with each output of `outs` (a part and its output's index) defined
/// as its function of its inputs: `call @uf(inputs it reads)`.
pub(crate) fn reading(f: &Func, outs: &[(&Part, &Out)]) -> Func {
    let mut g = f.clone();
    for (p, o) in outs {
        let call = Kind::Call(
            o.uf.clone(),
            o.deps
                .iter()
                .map(|d| (p.ins[*d].1, Arg::Local(p.ins[*d].0.clone())))
                .collect(),
        );
        for i in &mut g.blocks[p.block].insts[p.lines.clone()] {
            if i.name.as_ref() == Some(&o.line) {
                i.kind = call.clone();
            }
        }
    }
    g
}
