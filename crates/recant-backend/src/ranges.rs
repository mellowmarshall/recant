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
//! **Asserted accesses** (#921, #1063): [`asserted`], in its own module
//! ([`assertion`]); a called code's are in [`Called`].

pub mod assertion;
mod counted;
pub mod expr;
mod path;
mod writes;

pub use assertion::{Called, asserted, asserted_full, indexed};
pub use expr::ExprFact;

use crate::zeros::{SlotIndex, Written, begin, edges};
use crate::{Compiled, Error};
use recant_mir::ir::{BinOp, Expr, Instr, Link, MemOp, Proc, Region, UpdateOp, Value};
use recant_mir::wf::Checked;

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
    #[doc = "The unsigned word at a position plus a modular offset is below the bound."]
    OffsetBelow(usize, u32, u32),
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

fn block_writes(p: &Proc, b: usize) -> Option<Vec<Written>> {
    let blk = &p.blocks[b];
    if blk.body.iter().any(|i| matches!(i, Instr::Call { .. })) {
        return None;
    }
    let mut slots = SlotIndex::default();
    slots.reset(blk.head.values());
    let mut out = Vec::with_capacity(blk.body.len());
    for i in &blk.body {
        out.push(slots.step_written(i));
    }
    Some(out)
}

fn writers(ws: &[Written], x: usize) -> Vec<usize> {
    (0..ws.len()).filter(|&j| ws[j].contains(x)).collect()
}

fn is_update(p: &Proc, (b, j): (usize, usize), want: (UpdateOp, &Expr)) -> bool {
    matches!(&p.blocks[b].body[j], Instr::Update { op, e, .. } if *op == want.0 && e == want.1)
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
    es: &mut Option<Vec<(usize, usize)>>,
) -> Option<Shape> {
    let blk = &p.blocks[lp];
    let (Link::Fork(h), Link::Fork(t)) = (&blk.head, &blk.tail) else {
        return None;
    };
    if h.region != Region::Loop || t.region != Region::Loop {
        return None;
    }
    if blk.body.iter().any(|i| matches!(i, Instr::Call { .. })) {
        return None;
    }
    let mut slots = SlotIndex::default();
    slots.reset(blk.head.values());
    let mut ws = Vec::with_capacity(blk.body.len());
    let mut found = None;
    for (j, s) in blk.body.iter().enumerate() {
        if found.is_none()
            && let Instr::Mem {
                op: MemOp::Xor,
                addr,
                ..
            } = s
            && let Some((iv, bound)) = masked(addr)
        {
            found = Some((j, bound, slots.position(iv)));
        }
        ws.push(slots.step_written(s));
    }
    let (access, bound, i) = found?;
    if bound > msize {
        return None;
    }
    let i = i?;
    let Expr::Bin(BinOp::Eq, rv, z) = &t.cond else {
        return None;
    };
    let (Expr::Val(rv), Expr::Lit(0)) = (rv.as_ref(), z.as_ref()) else {
        return None;
    };
    let rem = t.values.position(*rv)?;
    let (wi, wr) = (writers(&ws, i), writers(&ws, rem));
    let ([u], [d]) = (wi.as_slice(), wr.as_slice()) else {
        return None;
    };
    let one = Expr::Lit(1);
    let ok = *d < access && *u > access && i != rem;
    if !ok
        || !is_update(p, (lp, *d), (UpdateOp::Sub, &one))
        || !is_update(p, (lp, *u), (UpdateOp::Add, &one))
    {
        return None;
    }
    // the back edge: straight, or through one empty bridge block
    let es = es.get_or_insert_with(|| edges(p)).as_slice();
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
    let pw = block_writes(p, pre)?;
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
    let n = p.blocks[pre].head.values().position(*nv)?;
    let zp = zeros.get(pre)?;
    if !pi.is_empty() || !writers(&pw, n).is_empty() || !zp.contains(&i) || !zp.contains(&rem) {
        return None;
    }
    if n == i || n == rem || !writers(&ws, n).is_empty() {
        return None;
    }
    // the contract: `n < 2^k`
    let high = !(bound - 1);
    bits.iter().find(|(x, m)| *x == n && m & high == high)?;
    flag_edge(p, es, pre, n, zeros).map(|begin| Shape {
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
fn flag_edge(
    p: &Proc,
    es: &[(usize, usize)],
    pre: usize,
    n: usize,
    zeros: &[Vec<usize>],
) -> Option<usize> {
    let b0 = begin(p)?;
    let into: Vec<usize> = es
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
    let fpos = f.values.position(*fv)?;
    let ws = block_writes(p, b0)?;
    let [j] = writers(&ws, fpos)[..] else {
        return None;
    };
    if !writers(&ws, n).is_empty() || !zeros.get(b0)?.contains(&fpos) || fpos == n {
        return None;
    }
    let nv = p.blocks[b0].head.values().get(n)?;
    let is_zero = Expr::Bin(BinOp::Eq, Box::new(Expr::Val(nv)), Box::new(Expr::Lit(0)));
    is_update(p, (b0, j), (UpdateOp::Xor, &is_zero)).then_some(b0)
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
    facts_full(main, bits, zeros, msize).0
}

/// [`facts`] with `main`'s normalized expression bounds side table (empty
/// when unused).
pub fn facts_full(
    main: &Proc,
    bits: &[(usize, u32)],
    zeros: &[Vec<usize>],
    msize: u32,
) -> (Ranged, Vec<Vec<ExprFact>>) {
    let mut facts = vec![Vec::new(); main.blocks.len()];
    let mut unmasked = Vec::new();
    let mut expr_facts = Vec::new();
    if bits.is_empty() {
        let ((fs, at), ef) = asserted_full(main, msize);
        facts = fs;
        unmasked = at;
        expr_facts = ef;
    }
    if !bits.is_empty() && !zeros.is_empty() {
        masked_loops(main, (bits, zeros, msize), &mut facts, &mut unmasked);
    }
    if unmasked.is_empty() {
        return ((Vec::new(), unmasked), Vec::new());
    }
    for f in &mut facts {
        f.sort_unstable();
        f.dedup();
    }
    unmasked.sort_unstable();
    unmasked.dedup();
    ((facts, unmasked), expr_facts)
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
    let mut es = None;
    for lp in 0..main.blocks.len() {
        let Some(s) = shape(main, lp, bits, zeros, msize, &mut es) else {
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

/// The address an access at `(block, statement)` of a code takes: its
/// `Val(i)` when it is in `unmasked` with a mask, else `addr`.
pub fn address(unmasked: &[(usize, usize)], at: (usize, usize), addr: &Expr) -> Expr {
    match (unmasked.binary_search(&at).is_ok(), masked(addr)) {
        (true, Some((v, _))) => Expr::Val(v),
        _ => addr.clone(),
    }
}

/// A program's range facts by block and its unmasked accesses.
pub type Ranged = (Vec<Vec<Fact>>, Vec<(usize, usize)>);

/// `main`'s zero sets and unmasked accesses, and the called codes'
/// asserted accesses, as the emission reads them.
pub(crate) type Under<'a> = (&'a [Vec<usize>], &'a [(usize, usize)], &'a [Called]);

/// The bits a program keeps, with its facts and unmasked accesses
/// `r`: all empty when no access is unmasked.
pub(crate) fn kept(bits: &[(usize, u32)], r: &Ranged) -> (Vec<(usize, u32)>, Ranged) {
    match r.1.is_empty() {
        true => (Vec::new(), (Vec::new(), Vec::new())),
        false => (bits.to_vec(), r.clone()),
    }
}

/// [`crate::compile_mem_under`] with the facts and unmasked accesses
/// `forged` in place of [`facts`]', and the called codes' `called` in
/// place of `assertion::called`'s: a near miss for the certificates' tests (#793,
/// #1063), which the structural check or the solver must refuse where it
/// is wrong. The emission leaves out the mask of each listed access whose
/// address has one, and the guard of every listed access.
pub fn forged(
    c: &Checked,
    msize: u32,
    zero: &[u32],
    forged: Ranged,
    called: Vec<Called>,
) -> Result<Compiled, Error> {
    crate::compile_ranged(c, msize, zero, Some((forged, Vec::new(), called)))
}

#[doc = "`forged` with an explicit expression-bounds side table for `main`."]
pub fn forged_expr(
    c: &Checked,
    msize: u32,
    zero: &[u32],
    forged: Ranged,
    expr_facts: Vec<Vec<ExprFact>>,
    called: Vec<Called>,
) -> Result<Compiled, Error> {
    crate::compile_ranged(c, msize, zero, Some((forged, expr_facts, called)))
}
