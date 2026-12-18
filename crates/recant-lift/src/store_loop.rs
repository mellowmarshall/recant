//! Loops with stores lifted as loops (#2039, a slice of #507): a loop of
//! more than one block that stores into a `&mut` slice, kept as one R-MIR
//! loop when its unrolling passes the size limit (`crate::embed`), with
//! the loops inside it unrolled (`crate::unroll`). recant-smt reads the
//! same form apart (`llvm_store_loop`) and proves it by induction on the
//! passes (`lift_store_loop`, `lift_store_loop_lemma`).
//!
//! **The form** (each part refused by name otherwise, [`read`]):
//! - one back edge, from the latch, whose branch leaves the loop when its
//!   condition is true; no other block of the loop leaves it (but into an
//!   unrolled loop's stop block), and no block of it jumps to itself;
//! - every phi of the header is a 32-bit counter: a constant from the
//!   entry edge, `add phi, 1` from the latch;
//! - the exit test is `icmp eq` of one counter's next value with a value
//!   from before the loop (or a constant), and that counter starts at 0;
//! - every store of the loop is in the latch, into a slice placed with a
//!   capacity (`crate::slice`), at a counter plus a constant, at most one
//!   store per slice; the function loads no slice the loop stores, and
//!   stores it nowhere else (a stored slice is `noalias`, so no other
//!   slice reaches its words);
//! - no value of the loop is read after it, and it calls no function.
//!
//! **The lifted loop** (`crate::store_loop_walk`): `from k == 0 do k += 1;
//! B; c ^= v; inv(B); c <=> m[s + i]; c <=> m[h + i]; x += 1 loop skip
//! until x_n == L`. `B` is the walk of one pass, Bennett, with the stores
//! left out; `c` a fresh carrier per store, `v` the stored value; `inv(B)`
//! clears every word `B` wrote; then the carrier puts `v` into the
//! shadow word `s + i` (`crate::store`) and takes the word it overwrote,
//! which it puts into word `h + i` of the slice's history region ([`place`])
//! and takes that word's 0. Each counter's variable steps by 1, and the
//! loop leaves where the tested counter's variable equals the limit.
//!
//! **The history region.** One word per word of the stored slice, after
//! the shadows. `C` starts by moving a fresh ancilla's 0 into each of its
//! words (`z <=> m[h + j]`, after the shadows' fill), so the region is 0
//! where the loop starts and `inv(C)` gives each word back. A store's
//! index steps by 1 each pass, so each pass reaches a word of the region
//! no earlier pass reached: that word still holds its 0.

use crate::error::Error;
use crate::llvm::{Bin, Function, Op, Operand, Pred, Term};
use crate::unroll::{self, Loop};
use recant_ast::ast::{Stmt, StmtKind};
use std::collections::{BTreeSet, HashMap};

/// A counter of a store loop: a header phi from a constant by 1.
#[derive(Clone, Debug)]
pub(crate) struct Counter {
    pub(crate) phi: String,
    pub(crate) line: usize,
    pub(crate) next: String,
}

/// A store of a store loop: into word `k + scale * (counter + plus)` of `array`.
#[derive(Clone, Debug)]
pub(crate) struct Stored {
    pub(crate) name: String,
    pub(crate) line: usize,
    pub(crate) array: usize,
    pub(crate) k: u32,
    pub(crate) counter: usize,
    pub(crate) plus: u32,
    pub(crate) scale: u32,
    pub(crate) value: Operand,
}

/// A loop in the form of the module documentation.
#[derive(Clone, Debug)]
pub(crate) struct StoreLoop {
    pub(crate) latch: usize,
    pub(crate) exit: usize,
    pub(crate) counters: Vec<Counter>,
    pub(crate) test: usize,
    pub(crate) limit: Operand,
    pub(crate) stores: Vec<Stored>,
}

fn refuse(f: &Function, lp: &Loop, msg: String) -> Error {
    Error::Unstructured {
        func: f.name.clone(),
        msg: format!("a store loop (`%{}`) {msg}", f.blocks[lp.header].label),
    }
}

/// The outermost loop of more than one block that stores into a placed
/// slice, if `f` has one.
pub(crate) fn candidate(f: &Function) -> Result<Option<Loop>, Error> {
    let all = unroll::loops(f)?;
    let slice_store = |b: usize| {
        f.blocks[b].insts.iter().any(|i| {
            matches!(i.op, Op::Store(a, ..)
                if f.memory.as_ref().is_some_and(|m| m.arrays[a].slice))
        })
    };
    Ok(all
        .iter()
        .find(|l| {
            l.blocks.len() > 1
                && l.blocks.iter().any(|&b| slice_store(b))
                && !all
                    .iter()
                    .any(|o| o.header != l.header && o.blocks.contains(&l.header))
        })
        .cloned())
}

/// `f` with its store loop's slices given their history regions, and the
/// loop's header, when `f` has a store loop in the form; its refusal when
/// the loop is not in the form.
pub(crate) fn looped(f: &Function) -> Result<Option<(Function, BTreeSet<String>)>, Error> {
    let Some(lp) = candidate(f)? else {
        return Ok(None);
    };
    let sl = read(f, &lp)?;
    let mut g = f.clone();
    place(&mut g, &sl)?;
    Ok(Some((
        g,
        BTreeSet::from([f.blocks[lp.header].label.clone()]),
    )))
}

/// Give each slice that `sl` stores its history region, after every other
/// region of the data memory, in array order.
fn place(f: &mut Function, sl: &StoreLoop) -> Result<(), Error> {
    let name = f.name.clone();
    let m = f
        .memory
        .as_mut()
        .ok_or_else(|| Error::Internal(format!("@{name}: a store loop with no memory")))?;
    let mut stored: Vec<usize> = sl.stores.iter().map(|s| s.array).collect();
    stored.sort_unstable();
    stored.dedup();
    for a in stored {
        let base = m.checked_msize().ok_or_else(|| Error::Unstructured {
            func: name.clone(),
            msg: "data memory reaches 2^32 words".into(),
        })?;
        m.arrays[a].history = Some(base);
    }
    Ok(())
}

/// The store loops of `f` at the headers `keep` (by label), each loop's
/// back edge, by block index.
pub(crate) type Kept = (HashMap<usize, StoreLoop>, Vec<(usize, usize)>);

/// The store loops of `f` at `keep`, read in the form.
pub(crate) fn kept(f: &Function, keep: &BTreeSet<String>) -> Result<Kept, Error> {
    let (mut loops, mut back) = (HashMap::new(), Vec::new());
    for label in keep {
        let lp = unroll::find(f, label)?;
        let sl = read(f, &lp)?;
        back.push((sl.latch, lp.header));
        loops.insert(lp.header, sl);
    }
    Ok((loops, back))
}

/// The defining instruction of local `n` among `blocks` of `f`.
fn def<'f>(f: &'f Function, blocks: &BTreeSet<usize>, n: &str) -> Option<&'f Op> {
    blocks
        .iter()
        .flat_map(|&b| &f.blocks[b].insts)
        .find(|i| i.name == n)
        .map(|i| &i.op)
}

/// Read loop `lp` of `f` in the form (module documentation).
pub(crate) fn read(f: &Function, lp: &Loop) -> Result<StoreLoop, Error> {
    let no = |m: String| refuse(f, lp, m);
    let index: HashMap<&str, usize> = (f.blocks.iter().enumerate())
        .map(|(i, b)| (b.label.as_str(), i))
        .collect();
    let at = |l: &str| index.get(l).copied();
    let [latch] = lp.latches[..] else {
        return Err(no("has more than one back edge".into()));
    };
    let Term::CondBr(Operand::Local(cond), t, e) = &f.blocks[latch].term else {
        return Err(no("has a latch that does not branch out of it".into()));
    };
    let exit = match (at(t), at(e)) {
        (Some(x), Some(h)) if h == lp.header && !lp.blocks.contains(&x) => x,
        _ => {
            return Err(no(
                "has a latch that does not leave it when its test is true".into(),
            ));
        }
    };
    for &b in &lp.blocks {
        for s in f.blocks[b].succs() {
            let s = at(s).ok_or_else(|| no(format!("jumps to a missing label `%{s}`")))?;
            let stop = f.blocks[s].term == Term::Stop;
            if s == b || (!lp.blocks.contains(&s) && !stop && b != latch) {
                return Err(no(format!(
                    "leaves from `%{}`, or loops there, not only from its latch",
                    f.blocks[b].label
                )));
            }
        }
    }
    let counters = counters(f, lp, latch).map_err(no)?;
    let (test, limit) = test(f, lp, latch, cond, &counters).map_err(no)?;
    let stores = stores(f, lp, latch, &counters).map_err(no)?;
    outside(f, lp).map_err(no)?;
    Ok(StoreLoop {
        latch,
        exit,
        counters,
        test,
        limit,
        stores,
    })
}

fn counters(f: &Function, lp: &Loop, latch: usize) -> Result<Vec<Counter>, String> {
    let latch = &f.blocks[latch].label;
    let mut out = Vec::new();
    for p in &f.blocks[lp.header].phis {
        let back = p.incoming.iter().filter(|(_, l)| l == latch);
        let entry = p.incoming.iter().filter(|(_, l)| l != latch);
        let (back, entry): (Vec<_>, Vec<_>) = (back.collect(), entry.collect());
        let next = match (&back[..], &entry[..]) {
            ([(Operand::Local(n), _)], [(Operand::Const(_), _)]) if p.width == 32 => {
                matches!(def(f, &lp.blocks, n), Some(Op::Bin(Bin::Add, Operand::Local(x), Operand::Const(1))) if *x == p.name)
                    .then(|| n.clone())
            }
            _ => None,
        };
        let next = next.ok_or_else(|| {
            format!(
                "has a phi `%{}` that is no 32-bit counter from a constant by 1",
                p.name
            )
        })?;
        out.push(Counter {
            phi: p.name.clone(),
            line: p.line,
            next,
        });
    }
    Ok(out)
}

fn test(
    f: &Function,
    lp: &Loop,
    latch: usize,
    cond: &str,
    counters: &[Counter],
) -> Result<(usize, Operand), String> {
    let form = || {
        "has an exit test that is not `icmp eq` of a counter's next value with a value from before the loop".to_string()
    };
    let Some(Op::Icmp(Pred::Eq, Operand::Local(next), limit)) =
        def(f, &BTreeSet::from([latch]), cond)
    else {
        return Err(form());
    };
    let c = counters
        .iter()
        .position(|c| c.next == *next)
        .ok_or_else(form)?;
    if let Operand::Local(l) = limit
        && (def(f, &lp.blocks, l).is_some()
            || lp
                .blocks
                .iter()
                .any(|&b| f.blocks[b].phis.iter().any(|p| p.name == *l)))
    {
        return Err(form());
    }
    let p = &f.blocks[lp.header].phis[c];
    if !p.incoming.iter().any(|(v, _)| *v == Operand::Const(0)) {
        return Err(format!(
            "has an exit counter `%{}` that does not start at 0",
            p.name
        ));
    }
    Ok((c, limit.clone()))
}

fn stores(
    f: &Function,
    lp: &Loop,
    latch: usize,
    counters: &[Counter],
) -> Result<Vec<Stored>, String> {
    let m = f.memory.as_ref().ok_or("has no memory")?;
    let mut out: Vec<Stored> = Vec::new();
    for &b in &lp.blocks {
        for i in &f.blocks[b].insts {
            match &i.op {
                Op::Call(callee, _) => return Err(format!("calls `@{callee}`")),
                Op::Store(a, k, x, v) => {
                    let p = &m.arrays[*a].param;
                    if b != latch {
                        return Err(format!("stores into `%{p}` outside its latch"));
                    }
                    if !m.arrays[*a].slice || m.arrays[*a].shadow.is_none() {
                        return Err(format!("stores into `%{p}`, which is no placed slice"));
                    }
                    let wpe = slice_wpe(f, &m.arrays[*a]).ok_or_else(|| {
                        format!("stores into `%{p}`, whose element word width is unsupported")
                    })?;
                    let (counter, plus, scale) = match wpe {
                        1 => {
                            if out.iter().any(|s| s.array == *a) {
                                return Err(format!("stores into `%{p}` twice"));
                            }
                            let (c, pl) = index(f, lp, counters, x).ok_or_else(|| {
                                format!(
                                    "stores into `%{p}` at an index that is no counter plus a constant"
                                )
                            })?;
                            (c, pl, 1)
                        }
                        2 => {
                            if *k > 1 {
                                return Err(format!(
                                    "stores into 8-byte slice `%{p}` at bad word offset {k}"
                                ));
                            }
                            if out.iter().any(|s| s.array == *a && s.k == *k) {
                                return Err(format!("stores into `%{p}` twice"));
                            }
                            let (c, pl) = scaled_index(f, lp, counters, x).ok_or_else(|| {
                                format!(
                                    "stores into 8-byte slice `%{p}` at an index that is not `shl (counter + constant), 1`"
                                )
                            })?;
                            (c, pl, 2)
                        }
                        _ => {
                            return Err(format!(
                                "stores into `%{p}`, whose element word width is {wpe}"
                            ));
                        }
                    };
                    out.push(Stored {
                        name: i.name.clone(),
                        line: i.line,
                        array: *a,
                        k: *k,
                        counter,
                        plus,
                        scale,
                        value: v.clone(),
                    });
                }
                _ => {}
            }
        }
    }
    for s in &out {
        if s.scale != 2 {
            continue;
        }
        let other = 1 - s.k;
        let paired = out.iter().any(|o| {
            o.array == s.array
                && o.k == other
                && o.scale == 2
                && o.counter == s.counter
                && o.plus == s.plus
        });
        if !paired {
            return Err(format!(
                "stores into 8-byte slice `%{}` without a matching lo/hi word pair",
                m.arrays[s.array].param
            ));
        }
    }
    for (b, i) in f
        .blocks
        .iter()
        .enumerate()
        .flat_map(|(b, k)| k.insts.iter().map(move |i| (b, i)))
    {
        let (Op::Load(a, ..) | Op::Store(a, ..)) = &i.op else {
            continue;
        };
        if !out.iter().any(|s| s.array == *a) {
            continue;
        }
        let ours = lp.blocks.contains(&b) && out.iter().any(|s| s.array == *a && s.name == i.name);
        if matches!(i.op, Op::Load(..)) || !ours {
            return Err(format!(
                "stores into `%{}`, which the function also loads or stores elsewhere",
                m.arrays[*a].param
            ));
        }
    }
    Ok(out)
}

/// The counter and constant of store index `x`: a counter phi, or `add`
/// of one and a constant.
fn index(f: &Function, lp: &Loop, counters: &[Counter], x: &Operand) -> Option<(usize, u32)> {
    let Operand::Local(n) = x else { return None };
    let phi = |n: &str| counters.iter().position(|c| c.phi == n);
    if let Some(c) = phi(n) {
        return Some((c, 0));
    }
    match def(f, &lp.blocks, n)? {
        Op::Bin(Bin::Add, Operand::Local(p), Operand::Const(k)) => Some((phi(p)?, *k)),
        _ => None,
    }
}

fn scaled_index(
    f: &Function,
    lp: &Loop,
    counters: &[Counter],
    x: &Operand,
) -> Option<(usize, u32)> {
    let Operand::Local(n) = x else { return None };
    match def(f, &lp.blocks, n)? {
        Op::Bin(Bin::Shl, inner, Operand::Const(1)) => index(f, lp, counters, inner),
        _ => None,
    }
}

fn slice_wpe(f: &Function, a: &crate::memory::Array) -> Option<u32> {
    let sl = f.slices.iter().find(|s| s.ptr == a.param)?;
    let wpe = a.len().checked_div(sl.capacity)?;
    (sl.capacity.checked_mul(wpe) == Some(a.len())).then_some(wpe)
}

/// No value of loop `lp` is read outside it.
fn outside(f: &Function, lp: &Loop) -> Result<(), String> {
    let defined: BTreeSet<&str> = lp
        .blocks
        .iter()
        .flat_map(|&b| {
            let blk = &f.blocks[b];
            (blk.phis.iter().map(|p| p.name.as_str()))
                .chain(blk.insts.iter().map(|i| i.name.as_str()))
        })
        .collect();
    let read = |o: &Operand| matches!(o, Operand::Local(n) if defined.contains(n.as_str()));
    for (b, blk) in f
        .blocks
        .iter()
        .enumerate()
        .filter(|(b, _)| !lp.blocks.contains(b))
    {
        let phis = blk
            .phis
            .iter()
            .flat_map(|p| p.incoming.iter().map(|(o, _)| o));
        let insts = blk.insts.iter().flat_map(|i| i.op.operands());
        let term: Vec<&Operand> = match &blk.term {
            Term::CondBr(c, ..) => vec![c],
            Term::Ret(vs) => vs.iter().collect(),
            _ => Vec::new(),
        };
        if let Some(Operand::Local(n)) = phis.chain(insts).chain(term).find(|o| read(o)) {
            return Err(format!(
                "has a value `%{n}` read after it, in `%{}`",
                f.blocks[b].label
            ));
        }
    }
    Ok(())
}

/// The deepest nesting of loops in `body` (`crate::Lifted::fuel`).
pub(crate) fn depth(body: &[Stmt]) -> u32 {
    body.iter()
        .map(|s| match &s.kind {
            StmtKind::Loop { b, r, .. } => 1 + depth(b).max(depth(r)),
            StmtKind::If { t, f, .. } => depth(t).max(depth(f)),
            _ => 0,
        })
        .max()
        .unwrap_or(0)
}
