//! The two-word `i64` and four-word `i128` groups a lift certificate may
//! run as their effect ([`crate::rmir_wide`], #1227, #1237), read from the
//! checker's own reading:
//! each group's 32-bit lines, the values they read from outside (its
//! inputs) and the values they give to the rest of the function (its
//! outputs), and the reading with each output an uninterpreted function
//! of the inputs it reads. Trusted code.
//!
//! A group is planned only when its lines ([`crate::llvm_wide128::names`]
//! of a four-word group, [`crate::llvm_two64::Group::words`] of a two-word
//! one) are one run of one block and each is a 32-bit (or narrower) line
//! that is **total**: from operands that are
//! not poison it gives no poison, and from poison operands it gives
//! poison (no flag, no `select`, a shift by a constant below the width,
//! `fshl`/`fshr` with no `range`), or a `freeze`. So an output's bits are
//! a function of the inputs' bits, and an output that reads no `freeze`
//! is poison exactly when an input it reads is: the poison of an
//! uninterpreted call of those inputs ([`crate::llvm_bv`]'s `Kind::Call`).
//! An output `freeze a` of a line `a` that only it reads and that reads no
//! `freeze` is never poison: `a` becomes the call, and the output stays
//! its `freeze`. Any other output is not planned, nor one that reads no
//! input (a constant).
//!
//! Two-word groups are planned only in a function with a product of two
//! run-time values (#1237: `poly1305::mul_mod`'s free 64-bit products,
//! which no whole-run query decides as lines); any other function's
//! queries stay as they were.
//!
//! Each output's function is named by its kind and its group's index in
//! that kind (`wide128.G.O`, `two64.G.O`): no two outputs share a name,
//! and a group is not planned when a name is one of a function `f` calls,
//! directly or through its callees ([`crate::llvm_scall::uf`]).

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

/// A group's lines in the reading: [`parts`] gives the four-word groups'
/// first, by index, then the two-word groups'.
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
    /// True when every value defined inside `lines` and read outside is in `outs`
    /// (no constant or frozen external outputs omitted).
    pub(crate) closed: bool,
}

/// Is `i` total (the module documentation)?
fn total(i: &Ins) -> bool {
    if i.width > 32 {
        return false;
    }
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

/// Is `g` a product of two run-time values (no constant operand)?
fn product(g: &crate::llvm_two64::Group) -> bool {
    matches!(&g.wide.kind, Kind::Bin { op, a: Arg::Local(_), b: Arg::Local(_), .. } if op == "mul")
}

/// A group of `f` the plan may take: its lines' names, and the prefix of
/// its outputs' functions' names.
type Lines = (Vec<String>, String);

/// Each group of `f` with its lines, the four-word groups first (none for
/// a load, a store or a parameter), then the two-word groups (none when a
/// line has no name, a store, and all when no group is a product of two
/// run-time values).
fn groups(f: &Func) -> Vec<Option<Lines>> {
    let wide = f.wide.iter().enumerate().map(|(gi, g)| {
        let skip = matches!(g.op, Op::Load | Op::Store | Op::Param);
        (!skip).then(|| (crate::llvm_wide128::names(g), format!("wide128.{gi}")))
    });
    let products = f.groups.iter().any(product);
    let two = f.groups.iter().enumerate().map(|(gi, g)| {
        let names: Option<Vec<String>> = g.words.iter().map(|i| i.name.clone()).collect();
        products.then_some(())?;
        Some((names?, format!("two64.{gi}")))
    });
    wide.chain(two).collect()
}

/// The part of the group of `f` with the lines `names`, its outputs'
/// functions named from `prefix`, or `None` when it is not planned.
fn part(f: &Func, (names, prefix): &Lines, taken: &HashSet<String>) -> Option<Part> {
    let names: HashSet<&String> = names.iter().collect();
    let named = |i: &Ins| i.name.as_ref().is_some_and(|n| names.contains(n));
    let block = f.blocks.iter().position(|b| b.insts.iter().any(named))?;
    let insts = &f.blocks[block].insts;
    let start = insts.iter().position(named)?;
    let lines = start..start + names.len();
    let run = insts.get(lines.clone())?;
    if names.is_empty() || !run.iter().all(|i| named(i) && total(i)) {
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
        .filter(|(_, n, _)| !deps[n.as_str()].0.is_empty())
        .enumerate()
        .map(|(oi, (i, n, line))| Out {
            name: n.clone(),
            width: i.width,
            uf: format!("{prefix}.{oi}"),
            deps: deps[n.as_str()].0.clone(),
            line,
        })
        .collect();
    let external = run
        .iter()
        .filter(|i| i.name.as_ref().is_some_and(|n| read.contains(n)))
        .count();
    let fresh = outs
        .iter()
        .all(|o| !taken.contains(&crate::llvm_scall::uf(&o.uf)));
    let closed = outs.len() == external;
    (fresh && !outs.is_empty()).then_some(Part {
        block,
        lines,
        ins,
        outs,
        closed,
    })
}

/// The planned parts of `f`, by group, the four-word groups first, then
/// the two-word groups (`None`: not planned).
pub(crate) fn parts(f: &Func) -> Vec<Option<Part>> {
    let taken = taken(f);
    (groups(f).iter())
        .map(|g| part(f, g.as_ref()?, &taken))
        .collect()
}

/// The names of the functions that stand for what `f` calls, directly or
/// through its callees (each callee's own name among them).
fn taken(f: &Func) -> HashSet<String> {
    let calls = std::iter::once(f)
        .chain(&f.callees)
        .flat_map(crate::llvm_scall::called);
    let callees = f.callees.iter().map(|c| c.name.clone());
    (calls.chain(callees))
        .map(|g| crate::llvm_scall::uf(&g))
        .collect()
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

#[cfg(test)]
#[path = "rmir_wide_plan_tests.rs"]
mod tests;
