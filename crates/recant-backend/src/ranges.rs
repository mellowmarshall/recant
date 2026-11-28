//! The range contract (#793): a power-of-two index mask `i & (2^k - 1)`
//! that a counted loop keeps below `2^k` is left out, so the access reads
//! `m[i]` with one `MXOR x, [ri]`. Only an exclusive or (`x ^= m[e]`) is
//! matched: an exchange keeps its mask.
//!
//! The contract ([`crate::compile_mem_under`]) gives, per variable, the
//! bits that are 0 at `main`'s entry; [`crate::zeros::bits`] keeps the
//! partial masks. [`facts`] is an untrusted tracker: the facts it gives
//! each block of `main` are claimed and proved by the simulation
//! certificates (recant-smt `sim_range`), and the structural check only
//! checks their form. It matches only this shape, by variable position:
//!
//! - A loop block whose body has an access `x ^= m[i & (2^k - 1)]`,
//!   `k >= 1` and `2^k <= msize`; before it the only write of `rem` is
//!   `rem -= 1`, after it the only write of `i` is `i += 1`, and nothing
//!   writes `n`. Its tail exits on `rem == 0`, and its back edge comes to
//!   its head straight or through one empty block (the bridge).
//! - One pre-header, the loop's only other predecessor, with `i` and
//!   `rem` in its zero set: the only write of either is `rem ^= n`.
//! - The pre-header is entered on the zero edge of the `begin` block's
//!   fork on a flag `f` (0 at entry) that `begin` sets as
//!   `f ^= (n == 0)`, and the contract makes `n < 2^k`.
//!
//! Then `begin` has `n < 2^k`, the pre-header also `n != 0`, and the loop
//! head and the bridge `i + rem == n`, `rem != 0`, `rem <= n`, `n < 2^k`.
//! So at the access `i = n - rem < n < 2^k`: the mask changes nothing.
//!
//! **Asserted accesses** (#921, [`asserted`]): with no partial mask in
//! the contract, an access of `main` at `m[i]` or `m[b + i]` leaves out
//! its bounds guard where an assertion keeps `i < n` with `b + n <= msize`
//! (in 64 bits, so `b + i` cannot wrap). A `.rc` array access is
//! `if 1 skip skip fi (i < n)`, the access, then the same assertion again
//! (recant-syntax `arrays::lower_access`). [`asserted`] is a must
//! dataflow by variable position, run both ways: a block's head that
//! asserts `i < n` (`Val(i) < Lit(n)`, `n > 0`) gives `Below(i, n)` on
//! its true label; a write of `i` (a call: of every word) drops it; a fork
//! on a literal never takes its other label, so that edge gives every
//! fact. Forward it gives the facts at each block's start, backward at
//! each block's end; forward, a block no run reaches ([`Fact::Dead`]:
//! every edge into it is such an edge or comes from such a block) gives
//! nothing to its successors, so the empty block on the never-taken arm
//! of `if 1` does not drop the fact at the assertion's join. The access needs the fact forward from its block's
//! start and backward from its block's end with `i` written by no
//! statement between, so a run in either direction, from any store,
//! reaches it only with `i < n`. The forward facts the access needs, and
//! every block they come through, are this module's [`Fact::Below`]: the
//! simulation certificates claim them at each edge and the access's
//! bound where it runs (recant-smt `sim_range`); the structural check
//! takes the unguarded address `b + i` only under that bound.

use crate::zeros::{begin, edges, step_slots, written};
use crate::{Compiled, Error};
use recant_mir::ir::{BinOp, Expr, Instr, Link, MemOp, Proc, Region, UpdateOp, Value};
use recant_mir::wf::Checked;
use std::collections::{BTreeSet, HashMap};

/// A fact about the words of a block's start, by variable position.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Fact {
    /// The word is below the bound (unsigned).
    Below(usize, u32),
    /// The word is not 0.
    NonZero(usize),
    /// `a + b == c` (mod 2^32).
    Sum(usize, usize, usize),
    /// `a <= b` (unsigned).
    Le(usize, usize),
    /// No run reaches the block (#921): every edge into it is one no run
    /// takes, or comes from such a block. Its words have no fact to meet,
    /// and its segment claims nothing.
    Dead,
}

/// The mask of an address `Val(v) & Lit(2^k - 1)`: `(v, 2^k)`.
pub fn masked(addr: &Expr) -> Option<(Value, u32)> {
    let Expr::Bin(BinOp::And, a, b) = addr else {
        return None;
    };
    match (a.as_ref(), b.as_ref()) {
        (Expr::Val(v), Expr::Lit(m)) if *m != 0 && m.wrapping_add(1) & m == 0 => {
            Some((*v, m.checked_add(1)?))
        }
        _ => None,
    }
}

/// The position of `v` in `slots`.
fn pos(slots: &[Value], v: Value) -> Option<usize> {
    slots.iter().position(|w| *w == v)
}

/// Each statement of block `b` of `p` with the positions it writes.
fn writes(p: &Proc, b: usize) -> Option<Vec<(Vec<usize>, Vec<Value>)>> {
    let blk = &p.blocks[b];
    let mut slots = blk.head.values().to_vec();
    let mut out = Vec::new();
    for i in &blk.body {
        let w = written(i, &slots)?;
        out.push((w, slots.clone()));
        step_slots(i, &mut slots);
    }
    Some(out)
}

/// The statements of `b` that write position `x`.
fn writers(ws: &[(Vec<usize>, Vec<Value>)], x: usize) -> Vec<usize> {
    (0..ws.len()).filter(|j| ws[*j].0.contains(&x)).collect()
}

/// Is statement `j` of block `b` `x op= lit` (by position)?
fn update(p: &Proc, (b, j): (usize, usize), x: usize, want: (UpdateOp, &Expr)) -> bool {
    let Some(ws) = writes(p, b) else { return false };
    matches!(&p.blocks[b].body[j], Instr::Update { op, src, e, .. }
        if *op == want.0 && e == want.1 && pos(&ws[j].1, *src) == Some(x))
}

/// One matched loop: its block, bridge, pre-header, access and positions.
struct Shape {
    lp: usize,
    bridge: Option<usize>,
    pre: usize,
    begin: usize,
    access: usize,
    i: usize,
    rem: usize,
    n: usize,
    bound: u32,
}

/// The loop at block `lp` of `p`, if it has the module doc's shape.
fn shape(
    p: &Proc,
    lp: usize,
    bits: &[(usize, u32)],
    zeros: &[Vec<usize>],
    msize: u32,
) -> Option<Shape> {
    let blk = &p.blocks[lp];
    let (Link::Fork(h), Link::Fork(t)) = (&blk.head, &blk.tail) else {
        return None;
    };
    if h.region != Region::Loop || t.region != Region::Loop {
        return None;
    }
    let ws = writes(p, lp)?;
    let (access, (iv, bound)) = blk.body.iter().enumerate().find_map(|(j, s)| match s {
        Instr::Mem {
            op: MemOp::Xor,
            addr,
            ..
        } => masked(addr).map(|m| (j, m)),
        _ => None,
    })?;
    if bound > msize {
        return None;
    }
    let i = pos(&ws[access].1, iv)?;
    let Expr::Bin(BinOp::Eq, rv, z) = &t.cond else {
        return None;
    };
    let (Expr::Val(rv), Expr::Lit(0)) = (rv.as_ref(), z.as_ref()) else {
        return None;
    };
    let rem = pos(t.values.as_slice(), *rv)?;
    let (wi, wr) = (writers(&ws, i), writers(&ws, rem));
    let ([u], [d]) = (wi.as_slice(), wr.as_slice()) else {
        return None;
    };
    let one = Expr::Lit(1);
    let ok = *d < access && *u > access && i != rem;
    if !ok
        || !update(p, (lp, *d), rem, (UpdateOp::Sub, &one))
        || !update(p, (lp, *u), i, (UpdateOp::Add, &one))
    {
        return None;
    }
    // the back edge: straight, or through one empty bridge block
    let es = edges(p);
    let into = |k: usize| es.iter().filter(move |(_, s)| *s == k).map(|(a, _)| *a);
    let back = t.labels[1];
    let bridge = p
        .blocks
        .iter()
        .position(|b| b.head.labels().contains(&back) && b.body.is_empty());
    let bridge = bridge.filter(|b| *b != lp && p.blocks[*b].tail.labels() == [h.labels[1]]);
    let from_back = |k: usize| k == lp || Some(k) == bridge;
    let pres: Vec<usize> = into(lp).filter(|k| !from_back(*k)).collect();
    let [pre] = pres.as_slice() else { return None };
    let pre = *pre;
    if !p.blocks[pre].tail.labels().contains(&h.labels[0]) {
        return None;
    }
    // the pre-header: `rem ^= n`, the only write of `i`, `rem` or `n`
    let pw = writes(p, pre)?;
    let (pi, pr) = (writers(&pw, i), writers(&pw, rem));
    let [r] = pr.as_slice() else { return None };
    let Instr::Update {
        op: UpdateOp::Xor,
        e: Expr::Val(nv),
        ..
    } = &p.blocks[pre].body[*r]
    else {
        return None;
    };
    let n = pos(&pw[*r].1, *nv)?;
    let zp = zeros.get(pre)?;
    if !pi.is_empty() || !writers(&pw, n).is_empty() || !zp.contains(&i) || !zp.contains(&rem) {
        return None;
    }
    if !update(p, (pre, *r), rem, (UpdateOp::Xor, &Expr::Val(*nv)))
        || n == i
        || n == rem
        || !writers(&ws, n).is_empty()
    {
        return None;
    }
    // the contract: `n < 2^k`
    let high = !(bound - 1);
    bits.iter().find(|(x, m)| *x == n && m & high == high)?;
    flag_edge(p, pre, n, zeros).map(|begin| Shape {
        lp,
        bridge,
        pre,
        begin,
        access,
        i,
        rem,
        n,
        bound,
    })
}

/// The `begin` block when `pre` is entered only on the zero edge of its
/// fork on a flag `f ^= (n == 0)`, `f` 0 at entry and the only write of
/// `f` and of `n` there.
fn flag_edge(p: &Proc, pre: usize, n: usize, zeros: &[Vec<usize>]) -> Option<usize> {
    let b0 = begin(p)?;
    let into: Vec<usize> = edges(p)
        .iter()
        .filter(|(_, s)| *s == pre)
        .map(|(a, _)| *a)
        .collect();
    if into != [b0] || p.blocks[pre].head.labels().len() != 1 {
        return None;
    }
    let Link::Fork(f) = &p.blocks[b0].tail else {
        return None;
    };
    let Expr::Val(fv) = &f.cond else { return None };
    if f.region != Region::If || !p.blocks[pre].head.labels().contains(&f.labels[1]) {
        return None;
    }
    let fpos = pos(&f.values, *fv)?;
    let ws = writes(p, b0)?;
    let [j] = writers(&ws, fpos)[..] else {
        return None;
    };
    let is_zero = Expr::Bin(
        BinOp::Eq,
        Box::new(Expr::Val(ws[j].1[n])),
        Box::new(Expr::Lit(0)),
    );
    let set = update(p, (b0, j), fpos, (UpdateOp::Xor, &is_zero));
    let ok = set && writers(&ws, n).is_empty() && zeros.get(b0)?.contains(&fpos) && fpos != n;
    ok.then_some(b0)
}

/// The facts of each block of `main` and its unmasked accesses
/// `(block, statement)`, sorted and unique (module doc); empty when no
/// loop has the shape.
pub fn facts(
    main: &Proc,
    bits: &[(usize, u32)],
    zeros: &[Vec<usize>],
    msize: u32,
) -> (Vec<Vec<Fact>>, Vec<(usize, usize)>) {
    let mut facts = vec![Vec::new(); main.blocks.len()];
    let mut unmasked = Vec::new();
    if bits.is_empty() {
        let (fs, at) = asserted(main, msize);
        facts = fs;
        unmasked = at;
    }
    if !bits.is_empty() && !zeros.is_empty() {
        masked_loops(main, (bits, zeros, msize), &mut facts, &mut unmasked);
    }
    if unmasked.is_empty() {
        return (Vec::new(), unmasked);
    }
    for f in &mut facts {
        f.sort_unstable();
        f.dedup();
    }
    unmasked.sort_unstable();
    unmasked.dedup();
    (facts, unmasked)
}

/// A contract's partial masks, `main`'s zero sets and `msize`.
type Masks<'a> = (&'a [(usize, u32)], &'a [Vec<usize>], u32);

/// The masked loops' facts and accesses (module doc), added to `facts`
/// and `unmasked`.
fn masked_loops(
    main: &Proc,
    (bits, zeros, msize): Masks<'_>,
    facts: &mut [Vec<Fact>],
    unmasked: &mut Vec<(usize, usize)>,
) {
    for lp in 0..main.blocks.len() {
        let Some(s) = shape(main, lp, bits, zeros, msize) else {
            continue;
        };
        let below = Fact::Below(s.n, s.bound);
        facts[s.begin].push(below);
        facts[s.pre].extend([Fact::NonZero(s.n), below]);
        let head = [
            Fact::Sum(s.i, s.rem, s.n),
            Fact::NonZero(s.rem),
            Fact::Le(s.rem, s.n),
            below,
        ];
        for b in std::iter::once(s.lp).chain(s.bridge) {
            facts[b].extend(head);
        }
        unmasked.push((s.lp, s.access));
    }
}

/// An edge of a procedure: `(pred, tail label index, succ, head label
/// index)`.
type Edge = (usize, usize, usize, usize);

/// Every edge of `p`, with the labels' indices.
fn labelled(p: &Proc) -> Vec<Edge> {
    let mut heads: HashMap<_, (usize, usize)> = HashMap::new();
    for (k, b) in p.blocks.iter().enumerate() {
        for (h, l) in b.head.labels().iter().enumerate() {
            heads.insert(*l, (k, h));
        }
    }
    let mut out = Vec::new();
    for (k, b) in p.blocks.iter().enumerate() {
        for (t, l) in b.tail.labels().iter().enumerate() {
            out.extend(heads.get(l).map(|&(s, h)| (k, t, s, h)));
        }
    }
    out
}

/// A head's assertion `Val(i) < Lit(n)`, `n > 0`: `(i's position, n)`.
fn asserts(head: &Link) -> Option<(usize, u32)> {
    let Link::Fork(f) = head else { return None };
    let Expr::Bin(BinOp::Lt, a, b) = &f.cond else {
        return None;
    };
    match (a.as_ref(), b.as_ref()) {
        (Expr::Val(v), Expr::Lit(n)) if *n > 0 => Some((pos(&f.values, *v)?, *n)),
        _ => None,
    }
}

/// Does no run take tail label `t` of `tail` (a fork on a literal)?
fn dead(tail: &Link, t: usize) -> bool {
    matches!(tail, Link::Fork(f) if matches!(f.cond, Expr::Lit(c) if t == usize::from(c != 0)))
}

/// The positions statements `range` of block `b` write (`None`: a call).
fn written_in(p: &Proc, b: usize, range: std::ops::Range<usize>) -> Option<BTreeSet<usize>> {
    let ws = writes(p, b)?;
    Some(ws[range].iter().flat_map(|w| w.0.clone()).collect())
}

/// `facts` without those of a position in `w` (`None`: all of them).
fn kill(facts: &BTreeSet<(usize, u32)>, w: Option<&BTreeSet<usize>>) -> BTreeSet<(usize, u32)> {
    match w {
        None => BTreeSet::new(),
        Some(w) => facts
            .iter()
            .filter(|f| !w.contains(&f.0))
            .copied()
            .collect(),
    }
}

/// The blocks of `p` no run reaches ([`Fact::Dead`]): all but `begin`
/// at first, then each with an edge a run may take from a reached block
/// is reached.
fn unreached(p: &Proc, es: &[Edge]) -> Vec<bool> {
    let mut gone: Vec<bool> = p
        .blocks
        .iter()
        .map(|b| !matches!(b.head, Link::Ends(_)))
        .collect();
    let mut changed = true;
    while changed {
        changed = false;
        for &(a, t, s, _) in es {
            if gone[s] && !gone[a] && !dead(&p.blocks[a].tail, t) {
                gone[s] = false;
                changed = true;
            }
        }
    }
    gone
}

/// The asserted bounds `(position, n)` of each block of `p`: at its start
/// (`forward`, edges from the blocks `gone` left out) or at its end
/// (module doc, Asserted accesses).
fn bounds(p: &Proc, es: &[Edge], forward: bool, gone: &[bool]) -> Vec<BTreeSet<(usize, u32)>> {
    let n = p.blocks.len();
    let all: BTreeSet<_> = p.blocks.iter().filter_map(|b| asserts(&b.head)).collect();
    let through: Vec<_> = (0..n)
        .map(|k| written_in(p, k, 0..p.blocks[k].body.len()))
        .collect();
    let ends = |k: usize| match forward {
        true => matches!(p.blocks[k].head, Link::Ends(_)),
        false => matches!(p.blocks[k].tail, Link::Ends(_)),
    };
    let mut at: Vec<_> = (0..n)
        .map(|k| {
            if ends(k) {
                BTreeSet::new()
            } else {
                all.clone()
            }
        })
        .collect();
    let mut changed = true;
    while changed {
        changed = false;
        for k in (0..n).filter(|k| !ends(*k)) {
            let mut acc: Option<BTreeSet<_>> = None;
            for &(a, t, s, h) in es {
                let (me, other) = if forward { (s, a) } else { (a, s) };
                if me != k || dead(&p.blocks[a].tail, t) || (forward && gone[a]) {
                    continue;
                }
                let mut got = kill(&at[other], through[other].as_ref());
                got.extend(asserts(&p.blocks[s].head).filter(|_| h == 0));
                acc = Some(match acc {
                    None => got,
                    Some(x) => x.intersection(&got).copied().collect(),
                });
            }
            let new = acc.unwrap_or_else(|| all.clone());
            if new != at[k] {
                at[k] = new;
                changed = true;
            }
        }
    }
    at
}

/// The address `Val(i)`, `Lit(b) + Val(i)` or `Val(i) + Lit(b)`:
/// `(i, b)`.
pub fn indexed(addr: &Expr) -> Option<(Value, u32)> {
    match addr {
        Expr::Val(v) => Some((*v, 0)),
        Expr::Bin(BinOp::Add, a, b) => match (a.as_ref(), b.as_ref()) {
            (Expr::Lit(k), Expr::Val(v)) | (Expr::Val(v), Expr::Lit(k)) => Some((*v, *k)),
            _ => None,
        },
        _ => None,
    }
}

/// Is every address `b + i` with `i < n` below `msize` (in 64 bits)?
fn fits(b: u32, n: u32, msize: u32) -> bool {
    u64::from(b) + u64::from(n) <= u64::from(msize)
}

/// The least bound of position `x` in `facts` under which `b + x` fits.
fn least(facts: &BTreeSet<(usize, u32)>, x: usize, b: u32, msize: u32) -> Option<u32> {
    facts
        .iter()
        .filter(|(y, n)| *y == x && fits(b, *n, msize))
        .map(|f| f.1)
        .min()
}

/// The asserted accesses of `main` and the facts they need (module doc,
/// Asserted accesses): the facts by block, and the accesses
/// `(block, statement)`, sorted.
pub fn asserted(main: &Proc, msize: u32) -> Ranged {
    let es = labelled(main);
    let gone = unreached(main, &es);
    let fwd = bounds(main, &es, true, &gone);
    let bwd = bounds(main, &es, false, &gone);
    let mut need: BTreeSet<(usize, (usize, u32))> = BTreeSet::new();
    let mut at = Vec::new();
    for (k, blk) in main.blocks.iter().enumerate() {
        let Some(ws) = writes(main, k) else { continue };
        for (j, s) in blk.body.iter().enumerate() {
            let Instr::Mem { addr, .. } = s else { continue };
            let Some((v, b)) = indexed(addr) else {
                continue;
            };
            let Some(x) = pos(&ws[j].1, v) else { continue };
            let before = written_in(main, k, 0..j);
            let after = written_in(main, k, j..blk.body.len());
            let fw = least(&kill(&fwd[k], before.as_ref()), x, b, msize);
            let bw = least(&kill(&bwd[k], after.as_ref()), x, b, msize);
            if let (Some(n), Some(_)) = (fw, bw) {
                need.insert((k, (x, n)));
                at.push((k, j));
            }
        }
    }
    // each fact comes through every live edge not asserting it, and a
    // block no run reaches is claimed so, with each such block before it
    let mut work: Vec<_> = need.iter().copied().collect();
    let mut dead_at = BTreeSet::new();
    while let Some((k, f)) = work.pop() {
        for &(a, t, _, h) in es.iter().filter(|e| e.2 == k) {
            let here = h == 0 && asserts(&main.blocks[k].head) == Some(f);
            if here || dead(&main.blocks[a].tail, t) {
                continue;
            }
            if gone[a] {
                dead_at.insert(a);
            } else if need.insert((a, f)) {
                work.push((a, f));
            }
        }
    }
    let mut more: Vec<usize> = dead_at.iter().copied().collect();
    while let Some(k) = more.pop() {
        for &(a, t, _, _) in es.iter().filter(|e| e.2 == k) {
            if gone[a] && !dead(&main.blocks[a].tail, t) && dead_at.insert(a) {
                more.push(a);
            }
        }
    }
    let mut facts = vec![Vec::new(); main.blocks.len()];
    for (k, (x, n)) in need {
        facts[k].push(Fact::Below(x, n));
    }
    for k in dead_at {
        facts[k].push(Fact::Dead);
    }
    (facts, at)
}

/// The address an access at `(block, statement)` of `main` takes:
/// its `Val(i)` when it is in `unmasked`, else `addr`.
pub fn address(unmasked: &[(usize, usize)], at: (usize, usize), addr: &Expr) -> Expr {
    match (unmasked.binary_search(&at).is_ok(), masked(addr)) {
        (true, Some((v, _))) => Expr::Val(v),
        _ => addr.clone(),
    }
}

/// A program's range facts by block and its unmasked accesses.
pub type Ranged = (Vec<Vec<Fact>>, Vec<(usize, usize)>);

/// `main`'s zero sets and unmasked accesses, as the emission reads them.
pub(crate) type Under<'a> = (&'a [Vec<usize>], &'a [(usize, usize)]);

/// The bits a program keeps, with its facts and unmasked accesses
/// `r`: all empty when no access is unmasked.
pub(crate) fn kept(bits: &[(usize, u32)], r: &Ranged) -> (Vec<(usize, u32)>, Ranged) {
    match r.1.is_empty() {
        true => (Vec::new(), (Vec::new(), Vec::new())),
        false => (bits.to_vec(), r.clone()),
    }
}

/// [`crate::compile_mem_under`] with the facts and unmasked accesses
/// `forged` in place of [`facts`]': a near miss for the certificates'
/// tests (#793), which the structural check or the solver must refuse
/// where it is wrong. The emission leaves out the mask of each listed
/// access whose address has one.
pub fn forged(c: &Checked, msize: u32, zero: &[u32], forged: Ranged) -> Result<Compiled, Error> {
    crate::compile_ranged(c, msize, zero, Some(forged))
}
