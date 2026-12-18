//! Assertion-only diamond superblocks for the Pass 3 reversible R-MIR
//! scheduler (`crate::sched`, issues #920, #27, #36, #12).
//!
//! Every native array bounds check and every `local`/`delocal` zero check
//! lowers to an assertion-only diamond `if 1 skip skip fi c`: a block whose
//! tail is the constant-true entry test `if 1 -> T F`, two empty arms that
//! pass every value through (`T -> Jt`, `F -> Jf`), and a join whose head is
//! the exit assertion `Jt Jf <- if c`. Such a diamond splits a straight-line
//! run into small blocks. A [`Chain`] is a maximal sequence of blocks joined
//! by these diamonds; [`schedule_chain`] schedules it as one superblock.
//!
//! **Identity links only.** A link passes one value per store variable in
//! store order, so it may permute slots. A diamond is transparent only when
//! its `if 1` tail passes each slot's own live value in place and each arm
//! passes its head values on unchanged; a diamond with any slot permutation
//! is not matched, and the chain ends there.
//!
//! **Guard nodes.** The chain's blocks are flattened into one straight-line
//! block (each join's head values renamed to the live values of their slots)
//! and each exit assertion becomes a guard node of [`Dag`]: it reads every
//! slot its assertion reads, writes nothing, and can stop with `SAssert`. So
//! RAW and WAR keep every writer of an asserted slot on its own side of the
//! guard, and guards stay totally ordered with each other, every data-memory
//! access, and every call ([`crate::sched::dag::HazardKind::GuardOrder`]):
//! the first stop of every run, forward or backward, is the same event with
//! the same stop code, and R-MIR stops carry no state (the same rule as an
//! update crossing a call or memory access, `crate::sched::schedule`). Only
//! register updates and swaps, which cannot stop on a module that passes
//! `park::check`, cross a guard.
//!
//! **Re-emission.** The scheduled order is rethreaded on the flat block
//! ([`rethread`]) and cut at its guards: the instructions before guard `k`
//! form block `k - 1`'s body, whose `if 1` tail passes the live values in
//! slot order (the identity it passed before); each join keeps its head
//! (and its assertion) unchanged, the instructions after it read its head
//! values, and the last block's tail keeps its order (each value renamed to
//! the live value of its own slot). Arms, heads, labels, regions, and
//! conditions never change.
//!
//! **Guards.** A changed chain is kept only after [`Dag::verify_order`] and
//! forward, backward, and round-trip interpreter agreement on the chain as a
//! standalone procedure (entry and exit park flags from its flag
//! instructions, sampled stores and memory), then the module-level
//! `wf::check` and `park::check` of `crate::sched::schedule_with`.

use super::{BlockReport, CALL_FUEL, SchedConfig, advance_live, sampled_stores, zero_mask};
use crate::ancilla;
use crate::emit::{rename_expr, rename_rest};
use crate::sched::beam::{ScheduleScore, schedule_dag};
use crate::sched::calls::{Footprints, rethread};
use crate::sched::dag::{Dag, Exit, Island, Node};
use recant_mir::interp::{Cell, State, run_state};
use recant_mir::ir::{
    BinOp, Block, Dir, Expr, FlagOp, Instr, Label, Link, Module, Proc, Region, Value,
};
use recant_mir::wf;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// A maximal run of blocks of one procedure joined by assertion-only
/// diamonds (see the module documentation).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chain {
    /// Block indices: the entry block, then each diamond's join, whose head
    /// is the diamond's exit assertion.
    pub members: Vec<usize>,
    /// Block indices of each diamond's empty `then` and `else` arms
    /// (`arms[k]` lies between `members[k]` and `members[k + 1]`).
    pub arms: Vec<[usize; 2]>,
}

/// The block whose head names each label.
fn landings(p: &Proc) -> HashMap<Label, usize> {
    let mut out = HashMap::new();
    for (k, b) in p.blocks.iter().enumerate() {
        for &l in b.head.labels() {
            out.insert(l, k);
        }
    }
    out
}

/// The assertion-only diamond leaving block `a`: its arms and its join.
fn diamond(p: &Proc, at: &HashMap<Label, usize>, a: usize) -> Option<([usize; 2], usize)> {
    let Link::Fork(f) = &p.blocks[a].tail else {
        return None;
    };
    if f.region != Region::If || f.cond != Expr::Lit(1) {
        return None;
    }
    // A link may permute slots; only an identity pass (slot `s` passes its
    // own live value) is transparent, which flattening and re-emission keep.
    let slot = ancilla::slots(&p.blocks[a]);
    if f.values
        .iter()
        .enumerate()
        .any(|(s, v)| slot.get(&v) != Some(&s))
    {
        return None;
    }
    let arm = |l: Label| -> Option<(usize, Label)> {
        let k = *at.get(&l)?;
        let b = &p.blocks[k];
        match (&b.head, &b.tail) {
            (Link::Jump(hl, hv), Link::Jump(tl, tv))
                if *hl == l && hv == tv && b.body.is_empty() =>
            {
                Some((k, *tl))
            }
            _ => None,
        }
    };
    let ((t, jt), (e, jf)) = (arm(f.labels[0])?, arm(f.labels[1])?);
    let j = *at.get(&jt)?;
    let Link::Fork(h) = &p.blocks[j].head else {
        return None;
    };
    let ok = h.region == Region::If && h.labels == [jt, jf] && j != a;
    ok.then_some(([t, e], j))
}

/// Every [`Chain`] of `p`, by entry block.
pub fn chains(p: &Proc) -> Vec<Chain> {
    let at = landings(p);
    let next: Vec<Option<([usize; 2], usize)>> =
        (0..p.blocks.len()).map(|a| diamond(p, &at, a)).collect();
    let joins: HashSet<usize> = next.iter().flatten().map(|&(_, j)| j).collect();
    let mut out = Vec::new();
    for a in (0..p.blocks.len()).filter(|a| !joins.contains(a)) {
        let (mut members, mut arms, mut cur) = (vec![a], Vec::new(), a);
        while let Some((pair, j)) = next[cur] {
            arms.push(pair);
            members.push(j);
            cur = j;
        }
        if !arms.is_empty() {
            out.push(Chain { members, arms });
        }
    }
    out
}

/// One node of a superblock: a flat-block instruction or guard `k` (the
/// exit assertion heading `members[k]`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Item {
    Instr(usize),
    Guard(usize),
}

/// A chain flattened into one straight-line block plus its guard nodes.
struct Superblock {
    flat: Block,
    items: Vec<Item>,
    dag: Dag,
}

/// Does `e` hold a literal (which the backend materializes in a scratch
/// temporary, so the assertion's last clear op rewrites that temporary)?
fn has_lit(e: &Expr) -> bool {
    match e {
        Expr::Lit(_) => true,
        Expr::Val(_) => false,
        Expr::Bin(_, a, b) => has_lit(a) || has_lit(b),
        Expr::Not(a) | Expr::Shift(_, a, _) => has_lit(a),
        Expr::Wide(_, args) => args.iter().any(has_lit),
    }
}

fn prefers_negate(e: &Expr) -> bool {
    match e {
        Expr::Bin(BinOp::Eq, ..) => true,
        Expr::Not(inner) => !matches!(inner.as_ref(), Expr::Not(_) | Expr::Bin(BinOp::Eq, ..)),
        _ => false,
    }
}

fn is_direct_var(cond: &Expr, negate: bool) -> bool {
    let eq_zero = |a: &Expr, b: &Expr| {
        matches!(
            (a, b),
            (Expr::Val(_), Expr::Lit(0)) | (Expr::Lit(0), Expr::Val(_))
        )
    };
    match (negate, cond) {
        (false, Expr::Val(_)) => true,
        (false, Expr::Not(inner)) => match inner.as_ref() {
            Expr::Not(v) => matches!(v.as_ref(), Expr::Val(_)),
            Expr::Bin(BinOp::Eq, a, b) => eq_zero(a, b),
            _ => false,
        },
        (true, Expr::Not(inner)) => matches!(inner.as_ref(), Expr::Val(_)),
        (true, Expr::Bin(BinOp::Eq, a, b)) => eq_zero(a, b),
        _ => false,
    }
}

/// The guard node of an exit assertion `cond` (over flat values), at `idx`;
/// `guard_lead` tracks whether the `if 1` entry emits `XORI r7, 1`,
/// `guard_trail` tracks whether the join emits trailing clear code, and
/// `uses_temp` marks a trailing clear op that rewrites a temporary.
fn guard_node(idx: usize, cond: &Expr, slot: &HashMap<Value, usize>) -> Node {
    let mut reads = Vec::new();
    cond.each_value(&mut |v| {
        if let Some(&s) = slot.get(&v) {
            reads.push(s);
        }
    });
    reads.sort_unstable();
    reads.dedup();
    let negate = prefers_negate(cond);
    let guard_lead = !negate;
    let guard_trail = !is_direct_var(cond, negate);
    Node {
        idx,
        reads,
        writes: Vec::new(),
        island: Island::Barrier,
        is_mem: false,
        is_flag: false,
        is_call: false,
        call_exact: false,
        is_guard: true,
        guard_lead,
        guard_trail,
        uses_temp: guard_trail && has_lit(cond),
        // The `BNZ`/`CBNZ` branches each read the condition register.
        rf_reads: 1,
        preds: Vec::new(),
        succs: Vec::new(),
        height: 0,
    }
}

fn flatten(p: &Proc, chain: &Chain, calls: &Footprints) -> Superblock {
    let mut flat = (*p.blocks[chain.members[0]]).clone();
    let mut items: Vec<Item> = (0..flat.body.len()).map(Item::Instr).collect();
    let mut conds = Vec::new();
    for (k, &bi) in chain.members.iter().enumerate().skip(1) {
        let b = &p.blocks[bi];
        let map: HashMap<Value, Value> = b.head.values().iter().zip(flat.tail.values()).collect();
        let mut cond = match &b.head {
            Link::Fork(f) => f.cond.clone(),
            _ => Expr::Lit(1),
        };
        rename_expr(&map, &mut cond);
        conds.push(cond);
        let from = flat.body.len();
        flat.body.extend(b.body.iter().cloned());
        flat.tail = b.tail.clone();
        rename_rest(&mut flat, from, &map);
        items.push(Item::Guard(k));
        items.extend((from..flat.body.len()).map(Item::Instr));
    }
    let vars = flat.head.values().len();
    let slot = ancilla::slots(&flat);
    let nodes = items
        .iter()
        .enumerate()
        .map(|(idx, it)| match *it {
            Item::Instr(i) => Node::of_instr(idx, &flat.body[i], &slot, calls, vars),
            Item::Guard(k) => guard_node(idx, &conds[k - 1], &slot),
        })
        .collect();
    let dag = Dag::from_nodes(vars, nodes);
    Superblock { flat, items, dag }
}

/// The superblock DAG of `chain` in its original layout: the entry block's
/// instructions, then for each join its guard node followed by its
/// instructions (exact callee footprints from `calls`).
pub fn dag(p: &Proc, chain: &Chain, calls: &Footprints) -> Dag {
    flatten(p, chain, calls).dag
}

/// [`flatten`] with the superblock DAG's procedure exit (its last member's).
fn exited(m: &Module, p: &Proc, chain: &Chain, calls: &Footprints) -> Superblock {
    let mut sb = flatten(p, chain, calls);
    sb.dag.exit = Exit::of(m, p, &sb.flat.tail);
    sb
}

/// The node indices of `order` between consecutive guards, one list per
/// chain member, each ended by the next guard (whose entry test is that
/// member's tail code).
fn stretches(sb: &Superblock, order: &[usize]) -> Vec<Vec<usize>> {
    let mut out = vec![Vec::new()];
    for &i in order {
        if let Some(s) = out.last_mut() {
            s.push(i);
        }
        if matches!(sb.items[i], Item::Guard(_)) {
            out.push(Vec::new());
        }
    }
    out
}

/// One [`BlockReport`] per member of `chain` in superblock order `kept`
/// (the identity when unchanged): its emitted code's score
/// ([`ScheduleScore::of_stretch`]), entered after the previous guard.
fn reports(
    p: &Proc,
    chain: &Chain,
    sb: &Superblock,
    kept: &[usize],
    new: Option<&[Block]>,
) -> Vec<BlockReport> {
    let ident: Vec<usize> = (0..sb.items.len()).collect();
    let score = |order: &[usize]| -> Vec<(usize, ScheduleScore)> {
        let mut entry = None;
        stretches(sb, order)
            .into_iter()
            .map(|st| {
                let s = ScheduleScore::of_stretch(&sb.dag, entry, &st);
                let has_guard = st.last().copied().filter(|&g| sb.dag.nodes[g].is_guard);
                entry = has_guard.filter(|&g| sb.dag.nodes[g].guard_trail);
                (st.len() - usize::from(has_guard.is_some()), s)
            })
            .collect()
    };
    let (before, after) = (score(&ident), score(kept));
    chain
        .members
        .iter()
        .enumerate()
        .map(|(k, &bi)| BlockReport {
            proc: p.name.clone(),
            block: bi,
            instrs: after[k].0,
            changed: new.is_some_and(|bs| bs[k] != *p.blocks[bi]),
            before: before[k].1,
            after: after[k].1,
        })
        .collect()
}

/// The [`BlockReport`]s of `chain` left unchanged.
pub(super) fn unchanged(
    m: &Module,
    p: &Proc,
    chain: &Chain,
    calls: &Footprints,
) -> Vec<BlockReport> {
    let sb = exited(m, p, chain, calls);
    let ident: Vec<usize> = (0..sb.items.len()).collect();
    reports(p, chain, &sb, &ident, None)
}

/// The chain's member blocks with the superblock in `order` (see the module
/// documentation), or `None` if the guards are out of order.
fn emit(p: &Proc, chain: &Chain, sb: &Superblock, order: &[usize]) -> Option<Vec<Block>> {
    let guards: Vec<usize> = order
        .iter()
        .filter_map(|&i| match sb.items[i] {
            Item::Guard(k) => Some(k),
            Item::Instr(_) => None,
        })
        .collect();
    if !guards.iter().copied().eq(1..chain.members.len()) {
        return None;
    }
    let flat_order: Vec<usize> = order
        .iter()
        .filter_map(|&i| match sb.items[i] {
            Item::Instr(j) => Some(j),
            Item::Guard(_) => None,
        })
        .collect();
    let re = rethread(&sb.flat, &flat_order);
    let slot = ancilla::slots(&re);
    let mut cur = re.head.values().to_vec();
    let mut entry = cur.clone();
    let mut body_iter = re.body.iter();
    let mut out = Vec::with_capacity(chain.members.len());
    for (k, stretch) in stretches(sb, order).into_iter().enumerate() {
        let orig = &p.blocks[chain.members[k]];
        let n = stretch
            .iter()
            .filter(|&&i| matches!(sb.items[i], Item::Instr(_)))
            .count();
        let body: Vec<Instr> = body_iter.by_ref().take(n).cloned().collect();
        body.iter()
            .for_each(|ins| advance_live(&mut cur, &slot, ins));
        let last = k + 1 == chain.members.len();
        let mut tail = if last {
            re.tail.clone()
        } else {
            orig.tail.clone()
        };
        if !last && let Link::Fork(f) = &mut tail {
            f.values = cur.as_slice().into();
        }
        let mut b = Block {
            head: orig.head.clone(),
            body,
            tail,
        };
        if k > 0 {
            let map: HashMap<Value, Value> =
                entry.iter().copied().zip(orig.head.values()).collect();
            rename_rest(&mut b, 0, &map);
        }
        entry = cur.clone();
        out.push(b);
    }
    Some(out)
}

/// The chain as a standalone `main` (entry head and exit tail as `begin` and
/// `end`), its arms included, with `m`'s procedures when `procs`.
fn chain_module(m: &Module, p: &Proc, chain: &Chain, members: &[Block], procs: bool) -> Module {
    let mut blocks: Vec<Arc<Block>> = members.iter().cloned().map(Arc::new).collect();
    if let Some(first) = blocks.first_mut() {
        let b = Arc::make_mut(first);
        b.head = Link::Ends(b.head.values().clone());
    }
    if let Some(last) = blocks.last_mut() {
        let b = Arc::make_mut(last);
        b.tail = Link::Ends(b.tail.values().clone());
    }
    blocks.extend(chain.arms.iter().flatten().map(|&k| p.blocks[k].clone()));
    Module {
        vars: m.vars.clone(),
        procs: if procs { m.procs.clone() } else { Vec::new() },
        main: Proc {
            borrowed: Vec::new(),
            name: "sched_chain".to_string(),
            blocks,
        },
    }
}

/// Entry and exit park flags of a chain's slots: a slot whose first flag
/// instruction is a wake starts parked in that mode (`park::check` makes
/// flags path-independent), a slot ends as its last park or wake leaves it,
/// and every other slot is live.
fn park_flags(members: &[Block], n: usize) -> (Vec<Option<bool>>, Vec<Option<bool>>) {
    let (mut entry, mut exit, mut seen) = (vec![None; n], vec![None; n], vec![false; n]);
    for b in members {
        let slot = ancilla::slots(b);
        for ins in &b.body {
            let Instr::Flag { op, src, .. } = ins else {
                continue;
            };
            let Some(&s) = slot.get(src) else { continue };
            match *op {
                FlagOp::Wake { z } if !seen[s] => (entry[s], exit[s]) = (Some(z), None),
                FlagOp::Wake { .. } => exit[s] = None,
                FlagOp::Park { z } => exit[s] = Some(z),
                FlagOp::Burn
                | FlagOp::Unburn
                | FlagOp::InExch
                | FlagOp::InEnd
                | FlagOp::OutCommit
                | FlagOp::UnInExch
                | FlagOp::UnInEnd
                | FlagOp::UnOutCommit => {}
            }
            seen[s] = true;
        }
    }
    (entry, exit)
}

fn state(words: &[u32], n: usize, parks: &[Option<bool>]) -> State {
    State {
        vars: (0..n)
            .map(|s| Cell {
                w: words[s],
                park: parks[s],
            })
            .collect(),
        mem: words[n..].to_vec(),
    }
}

/// Forward, backward, and round-trip agreement of the original and the
/// rescheduled chain on sampled stores (see the module documentation).
fn verify_chain(m: &Module, p: &Proc, chain: &Chain, new: &[Block]) -> bool {
    let old: Vec<Block> = chain
        .members
        .iter()
        .map(|&b| (*p.blocks[b]).clone())
        .collect();
    let instrs = || old.iter().flat_map(|b| &b.body);
    let has_call = instrs().any(|i| matches!(i, Instr::Call { .. }));
    let has_mem = instrs().any(|i| matches!(i, Instr::Mem { .. }));
    let mut ma = chain_module(m, p, chain, &old, has_call);
    let mut mb = chain_module(m, p, chain, new, has_call);
    if has_call {
        super::validation::prune_pair(&mut ma, &mut mb);
    }
    let Ok(ca) = wf::check(&ma) else { return false };
    let checked = if has_call {
        ca.kept().recheck(&mb, None).0
    } else {
        wf::check(&mb)
    };
    let Ok(cb) = checked else { return false };
    let n = m.vars.len();
    let mut addr_vars = vec![false; n];
    for b in &old {
        let slot = ancilla::slots(b);
        for ins in &b.body {
            if let Instr::Mem { addr, .. } = ins {
                addr.each_value(&mut |v| {
                    slot.get(&v).into_iter().for_each(|&s| addr_vars[s] = true)
                });
            }
        }
    }
    let mut stores = sampled_stores(n, if has_mem { 64 } else { 0 }, &addr_vars, 24);
    zero_mask(&mut stores, n);
    let (entry, exit) = park_flags(&old, n);
    let go = |c: &wf::Checked, dir: Dir, s: State| run_state(c, dir, CALL_FUEL, 0, s);
    stores.iter().all(|st| {
        let (s0, e0) = (state(st, n, &entry), state(st, n, &exit));
        let fa = go(&ca, Dir::Forward, s0.clone());
        let same = fa == go(&cb, Dir::Forward, s0.clone())
            && go(&ca, Dir::Backward, e0.clone()) == go(&cb, Dir::Backward, e0);
        same && match fa {
            Ok(end) => go(&cb, Dir::Backward, end) == Ok(s0),
            Err(_) => true,
        }
    })
}

/// Schedule `chain` of procedure `p` (of module `m`) as one superblock.
/// Returns the new member blocks when the order changed and passed every
/// guard, and one [`BlockReport`] per member (its stretch's scores).
pub(super) fn schedule_chain(
    m: &Module,
    p: &Proc,
    chain: &Chain,
    calls: &Footprints,
    cfg: &SchedConfig,
) -> (Option<Vec<Block>>, Vec<BlockReport>) {
    let sb = exited(m, p, chain, calls);
    let ident: Vec<usize> = (0..sb.items.len()).collect();
    let (order, _, _) = schedule_dag(&sb.dag, cfg);
    let new = (order != ident && sb.dag.verify_order(&order).is_ok())
        .then(|| emit(p, chain, &sb, &order))
        .flatten()
        .filter(|new| verify_chain(m, p, chain, new));
    let kept = if new.is_some() { &order } else { &ident };
    let reports = reports(p, chain, &sb, kept, new.as_deref());
    (new, reports)
}
