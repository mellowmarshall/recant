//! The store loops of a function, read by the checker apart from the
//! lifter (`recant_lift::store_loop`, #2039): after the checker unrolls
//! the loops the lifter states it unrolled ([`crate::llvm_unroll`]), each
//! loop of more than one block left must be one, or the function is
//! refused. The structural check takes its lifted loop
//! ([`crate::lift_store_loop`]) and the lemmas prove it by induction on
//! the passes ([`crate::lift_store_loop_lemma`]).
//!
//! **The form**, each part refused by name otherwise:
//! - the loop of header `h` is `h` and every block that reaches `h`'s one
//!   back edge without passing `h`; no edge enters it but into `h`;
//! - the back edge's block (the latch) ends `br i1 c, label %x, label %h`,
//!   `x` outside the loop; no other block leaves the loop but into a
//!   [`Term::Beyond`] block, and none jumps to itself;
//! - each phi of `h` is a 32-bit counter: an integer from the edge from
//!   outside, `add p, 1` (any flags) of itself from the latch;
//! - `c` is `icmp eq` of one counter's next value with a value defined
//!   outside the loop (or an integer), and that counter starts at 0;
//! - each run-time store of the loop is in the latch, into a placed slice
//!   with a shadow, at a counter or `add` of a counter and an integer; one
//!   store per slice; no load of a stored slice and no other store into
//!   it anywhere in the function;
//! - no call in the loop, and no value of the loop read outside it;
//! - no other store loop in the function: the history regions serve one.
//!
//! **The history regions** ([`placed`]): each stored slice gets one word
//! per word after every other region of the data memory, in array order.

use crate::llvm_ir::{Arg, Blk, Func, Kind, Term};
use recant_lift::Unrolled;
use std::collections::BTreeSet;

/// A counter: a header phi and its next value.
#[derive(Clone, Debug)]
pub(crate) struct Counter {
    pub(crate) phi: String,
    pub(crate) next: String,
}

/// A store of the latch: its instruction, array, counter, constant, and word scale.
#[derive(Clone, Debug)]
pub(crate) struct Stored {
    pub(crate) at: usize,
    pub(crate) array: usize,
    pub(crate) counter: usize,
    pub(crate) plus: u64,
    pub(crate) scale: u32,
}

/// A loop in the form (module documentation).
#[derive(Clone, Debug)]
pub(crate) struct StoreLoop {
    pub(crate) header: usize,
    pub(crate) latch: usize,
    pub(crate) exit: usize,
    pub(crate) counters: Vec<Counter>,
    pub(crate) test: usize,
    pub(crate) limit: Arg,
    pub(crate) stores: Vec<Stored>,
}

fn targets(b: &Blk) -> Vec<&str> {
    match &b.term {
        Term::Br(l) => vec![l.as_str()],
        Term::CondBr(_, t, e) => vec![t.as_str(), e.as_str()],
        Term::Ret(_) | Term::Beyond => Vec::new(),
    }
}

fn at(f: &Func, l: &str) -> Result<usize, String> {
    f.blocks
        .iter()
        .position(|b| b.label == l)
        .ok_or(format!("no block `%{l}`"))
}

/// The back edges of `f` (latch, header): edges to a block on the path of
/// a depth-first walk from the entry.
pub(crate) fn back_edges(f: &Func) -> Result<Vec<(usize, usize)>, String> {
    let succ: Vec<Vec<usize>> = (f.blocks.iter())
        .map(|b| targets(b).into_iter().map(|l| at(f, l)).collect())
        .collect::<Result<_, _>>()?;
    let mut state = vec![0u8; f.blocks.len()];
    let (mut out, mut stack) = (Vec::new(), vec![(0usize, 0usize)]);
    state[0] = 1;
    while let Some((v, k)) = stack.pop() {
        let Some(&w) = succ[v].get(k) else {
            state[v] = 2;
            continue;
        };
        stack.push((v, k + 1));
        match state[w] {
            0 => {
                state[w] = 1;
                stack.push((w, 0));
            }
            1 => out.push((v, w)),
            _ => {}
        }
    }
    Ok(out)
}

/// The store loop of `f`, read in the form, if it has one; every loop of
/// more than one block must be one, and there is at most one.
pub(crate) fn read(f: &Func) -> Result<Vec<StoreLoop>, String> {
    let back = back_edges(f)?;
    let mut out = Vec::new();
    for &(latch, h) in &back {
        if latch == h {
            continue;
        }
        let label = &f.blocks[h].label;
        let no = |m: &str| format!("store loop `%{label}`: {m}");
        if back.iter().filter(|(_, t)| *t == h).count() != 1 {
            return Err(no("more than one back edge"));
        }
        let mut blocks = BTreeSet::from([h]);
        let mut todo = vec![latch];
        while let Some(b) = todo.pop() {
            if blocks.insert(b) {
                for (p, blk) in f.blocks.iter().enumerate() {
                    if targets(blk).contains(&f.blocks[b].label.as_str()) {
                        todo.push(p);
                    }
                }
            }
        }
        out.push(form(f, (h, latch), blocks).map_err(|e| no(&e))?);
    }
    if out.len() > 1 {
        return Err("more than one store loop: a history region serves one loop".into());
    }
    Ok(out)
}

/// The definition of local `n` in `blocks`, if one defines it.
fn def<'f>(f: &'f Func, blocks: &BTreeSet<usize>, n: &str) -> Option<&'f Kind> {
    let mut all = blocks.iter().flat_map(|&b| &f.blocks[b].insts);
    all.find(|i| i.name.as_deref() == Some(n)).map(|i| &i.kind)
}

fn form(
    f: &Func,
    (h, latch): (usize, usize),
    blocks: BTreeSet<usize>,
) -> Result<StoreLoop, String> {
    for (_, blk) in f
        .blocks
        .iter()
        .enumerate()
        .filter(|(b, _)| !blocks.contains(b))
    {
        if targets(blk)
            .iter()
            .any(|l| at(f, l).is_ok_and(|t| t != h && blocks.contains(&t)))
        {
            return Err(format!("entered at `%{}`, not its header", blk.label));
        }
    }
    let Term::CondBr(Arg::Local(c), x, back) = &f.blocks[latch].term else {
        return Err("its latch does not branch on a value".into());
    };
    let exit = at(f, x)?;
    if at(f, back)? != h || blocks.contains(&exit) {
        return Err("its latch does not leave it when its test is true".into());
    }
    for &b in &blocks {
        for t in targets(&f.blocks[b]) {
            let t = at(f, t)?;
            let beyond = f.blocks[t].term == Term::Beyond;
            if t == b || (!blocks.contains(&t) && !beyond && b != latch) {
                return Err(format!(
                    "it leaves from `%{}`, or loops there, not only from its latch",
                    f.blocks[b].label
                ));
            }
        }
    }
    let latch_label = &f.blocks[latch].label;
    let mut counters = Vec::new();
    for p in &f.blocks[h].phis {
        let next = match &p.incoming[..] {
            [(Arg::Local(n), l), (Arg::Int(_), _)] | [(Arg::Int(_), _), (Arg::Local(n), l)]
                if l == latch_label && p.width == 32 =>
            {
                matches!(def(f, &blocks, n), Some(Kind::Bin { op, a: Arg::Local(a), b: Arg::Int(1), .. })
                    if op == "add" && *a == p.name)
                .then(|| n.clone())
            }
            _ => None,
        };
        let next = next.ok_or(format!(
            "its phi `%{}` is no 32-bit counter from an integer by 1",
            p.name
        ))?;
        counters.push(Counter {
            phi: p.name.clone(),
            next,
        });
    }
    let test_form =
        "its exit test is not `icmp eq` of a counter's next value with a value from before it";
    let Some(Kind::Icmp {
        pred,
        a: Arg::Local(next),
        b: limit,
        w: 32,
        ..
    }) = def(f, &BTreeSet::from([latch]), c)
    else {
        return Err(test_form.into());
    };
    let test = counters.iter().position(|k| k.next == *next);
    let inside = |n: &str| {
        def(f, &blocks, n).is_some()
            || blocks
                .iter()
                .any(|&b| f.blocks[b].phis.iter().any(|p| p.name == n))
    };
    let test = match (test, limit) {
        (Some(_), Arg::Local(l)) if inside(l) => None,
        (Some(t), Arg::Local(_) | Arg::Int(_)) if pred == "eq" => Some(t),
        _ => None,
    }
    .ok_or(test_form)?;
    let tested = &f.blocks[h].phis[test];
    if !tested.incoming.iter().any(|(a, _)| *a == Arg::Int(0)) {
        return Err(format!(
            "its exit counter `%{}` does not start at 0",
            tested.name
        ));
    }
    let stores = stores(f, &blocks, latch, &counters)?;
    for (b, blk) in f
        .blocks
        .iter()
        .enumerate()
        .filter(|(b, _)| !blocks.contains(b))
    {
        let phis = blk
            .phis
            .iter()
            .flat_map(|p| p.incoming.iter().map(|(a, _)| a));
        let insts = blk.insts.iter().flat_map(|i| args(&i.kind));
        let term = match &blk.term {
            Term::CondBr(c, ..) => vec![c],
            Term::Ret(vs) => vs.iter().collect(),
            _ => Vec::new(),
        };
        if let Some(Arg::Local(n)) = phis
            .chain(insts)
            .chain(term)
            .find(|a| matches!(a, Arg::Local(n) if inside(n)))
        {
            return Err(format!(
                "its value `%{n}` is read after it, in `%{}`",
                f.blocks[b].label
            ));
        }
    }
    Ok(StoreLoop {
        header: h,
        latch,
        exit,
        counters,
        test,
        limit: limit.clone(),
        stores,
    })
}

/// The operands of an instruction.
fn args(k: &Kind) -> Vec<&Arg> {
    match k {
        Kind::Bin { a, b, .. } | Kind::Icmp { a, b, .. } => vec![a, b],
        Kind::Select(c, a, b) => vec![c, a, b],
        Kind::Cast { a, .. } | Kind::Freeze(a) | Kind::Assume(a) => vec![a],
        Kind::Intrinsic(_, xs) => xs.iter().map(|(a, _)| a).collect(),
        Kind::Call(_, xs) => xs.iter().map(|(_, a)| a).collect(),
        Kind::NoPanic { c, .. } => vec![c],
        Kind::Load { idx, .. } => vec![idx],
        Kind::Store { idx, val, .. } => vec![idx, val],
    }
}

fn stores(
    f: &Func,
    blocks: &BTreeSet<usize>,
    latch: usize,
    counters: &[Counter],
) -> Result<Vec<Stored>, String> {
    let m = f.memory.as_ref().ok_or("it stores into no memory")?;
    let mut out: Vec<Stored> = Vec::new();
    for &b in blocks {
        for (i, ins) in f.blocks[b].insts.iter().enumerate() {
            if let Kind::Call(g, _) = &ins.kind {
                return Err(format!("it calls `@{g}`"));
            }
            let Kind::Store {
                array, off, idx, ..
            } = &ins.kind
            else {
                continue;
            };
            let a = &m.arrays[*array];
            if b != latch {
                return Err(format!("it stores into `%{}` outside its latch", a.name));
            }
            let Some(sl) = f.slices.iter().find(|s| s.ptr == a.name) else {
                return Err(format!("it stores into `%{}`, no placed slice", a.name));
            };
            if a.shadow.is_none() {
                return Err(format!("it stores into `%{}`, no placed slice", a.name));
            }
            let wpe = a
                .len()
                .checked_div(sl.capacity)
                .filter(|w| sl.capacity.checked_mul(*w) == Some(a.len()))
                .ok_or_else(|| format!("it stores into `%{}`, bad element word width", a.name))?;
            let read_idx = |arg: &Arg| -> Option<(usize, u64)> {
                let phi = |n: &str| counters.iter().position(|c| c.phi == n);
                match arg {
                    Arg::Local(n) if phi(n).is_some() => Some((phi(n)?, 0)),
                    Arg::Local(n) => match def(f, blocks, n) {
                        Some(Kind::Bin {
                            op,
                            a: Arg::Local(p),
                            b: Arg::Int(k),
                            ..
                        }) if op == "add" => Some((phi(p)?, *k)),
                        _ => None,
                    },
                    _ => None,
                }
            };
            let (counter, plus, scale) = match wpe {
                1 => {
                    if out.iter().any(|s| s.array == *array) {
                        return Err(format!("it stores into `%{}` twice", a.name));
                    }
                    let (c, pl) = read_idx(idx).ok_or_else(|| {
                        format!(
                            "it stores into `%{}` at an index that is no counter plus an integer",
                            a.name
                        )
                    })?;
                    (c, pl, 1)
                }
                2 => {
                    if *off > 1 {
                        return Err(format!(
                            "it stores into 8-byte slice `%{}` at bad word offset {off}",
                            a.name
                        ));
                    }
                    if out.iter().any(|s| {
                        s.array == *array
                            && matches!(
                                &f.blocks[latch].insts[s.at].kind,
                                Kind::Store { off: o, .. } if o == off
                            )
                    }) {
                        return Err(format!("it stores into `%{}` twice", a.name));
                    }
                    let scaled = match idx {
                        Arg::Local(n) => match def(f, blocks, n) {
                            Some(Kind::Bin {
                                op,
                                flags,
                                a: inner,
                                b: Arg::Int(1),
                            }) if op == "shl" && flags.iter().any(|fl| fl == "nuw") => {
                                read_idx(inner)
                            }
                            _ => None,
                        },
                        _ => None,
                    };
                    let (c, pl) = scaled.ok_or_else(|| {
                        format!(
                            "it stores into 8-byte slice `%{}` at an index that is not `shl nuw (counter + integer), 1`",
                            a.name
                        )
                    })?;
                    (c, pl, 2)
                }
                _ => {
                    return Err(format!(
                        "it stores into `%{}`, whose element word width is {wpe}",
                        a.name
                    ));
                }
            };
            out.push(Stored {
                at: i,
                array: *array,
                counter,
                plus,
                scale,
            });
        }
    }
    for s in &out {
        if s.scale != 2 {
            continue;
        }
        let Kind::Store { off, .. } = &f.blocks[latch].insts[s.at].kind else {
            continue;
        };
        let other = 1 - *off;
        let paired = out.iter().any(|o| {
            o.array == s.array
                && o.scale == 2
                && o.counter == s.counter
                && o.plus == s.plus
                && matches!(
                    &f.blocks[latch].insts[o.at].kind,
                    Kind::Store { off: oo, .. } if *oo == other
                )
        });
        if !paired {
            return Err(format!(
                "it stores into 8-byte slice `%{}` without a matching lo/hi word pair",
                m.arrays[s.array].name
            ));
        }
    }
    for (b, blk) in f.blocks.iter().enumerate() {
        for (i, ins) in blk.insts.iter().enumerate() {
            let (Kind::Load { array, .. } | Kind::Store { array, .. }) = &ins.kind else {
                continue;
            };
            let ours = out.iter().any(|s| b == latch && s.at == i);
            if out.iter().any(|s| s.array == *array) && !ours {
                return Err(format!(
                    "it stores into `%{}`, which the function loads or stores elsewhere",
                    m.arrays[*array].name
                ));
            }
        }
    }
    Ok(out)
}

/// `f` (unrolled as the lifter states) with the history regions of its
/// store loops' slices placed (module documentation).
pub(crate) fn placed(f: &Func) -> Result<Func, String> {
    let loops = read(f)?;
    let mut g = f.clone();
    let Some(m) = g.memory.as_mut() else {
        return Ok(g);
    };
    let mut stored: Vec<usize> = loops
        .iter()
        .flat_map(|l| l.stores.iter().map(|s| s.array))
        .collect();
    stored.sort_unstable();
    stored.dedup();
    for a in stored {
        let n = m.arrays[a].len();
        m.arrays[a].history = Some(m.msize);
        m.msize = m
            .msize
            .checked_add(n)
            .ok_or("data memory reaches 2^32 words")?;
    }
    Ok(g)
}

/// `f`'s reading with its history regions, unrolled as `unrolled` states
/// to find its store loops ([`placed`]); `f` as it is when it writes no
/// array, or when that reading fails (a layout the lifter states with a
/// history region then differs from it, and `lift-mem` refuses it).
pub(crate) fn layout(f: &Func, unrolled: &[Unrolled]) -> Func {
    let mut out = f.clone();
    let written = f
        .memory
        .as_ref()
        .is_some_and(|m| m.arrays.iter().any(|a| a.shadow.is_some()));
    if let Some(g) = written
        .then(|| {
            crate::llvm_unroll::by(f, unrolled)
                .and_then(|g| placed(&g))
                .ok()
        })
        .flatten()
    {
        out.memory = g.memory;
    }
    out
}
