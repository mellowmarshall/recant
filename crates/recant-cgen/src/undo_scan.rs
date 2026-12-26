#![doc = "Step classification and pre-filtering for undo pair discovery."]

use crate::expr::c;
use crate::footprint::{Facts, Footprint};
use crate::memory::{Words, span};
use crate::shape::Node;
use crate::undo::MOST;
use crate::vars::Vars;
use crate::wide_fuse::wide_xor_spec;
use recant_mir::invert;
use recant_mir::ir::{Dir, Expr, Instr, MemOp, UpdateOp};
use std::collections::{BTreeSet, HashMap};

const LOOP_MOST: usize = 512;
const BULK_MOST: usize = 4096;
const MEM_MOST: u64 = 4096;

const CALL_FWD: u8 = 1;
const CALL_BWD: u8 = 2;
const CALL_BOTH: u8 = CALL_FWD | CALL_BWD;
const UPD_ADD: u8 = 1;
const UPD_SUB: u8 = 2;
const UPD_ADD_SUB: u8 = UPD_ADD | UPD_SUB;
const UPD_ROTL: u8 = 4;
const UPD_ROTR: u8 = 8;
const UPD_ROT: u8 = UPD_ROTL | UPD_ROTR;
const UPD_XOR1: u8 = 16;
const UPD_XOR2: u8 = 32;

pub(crate) enum Key {
    Call(Dir, usize),
    Update(usize, UpdateOp, String),
    WideXor(usize, bool, String, String),
    MemXor(usize, String),
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum KeyRef<'a> {
    Call(Dir, usize),
    Update(usize, UpdateOp, &'a str),
    WideXor(usize, bool, &'a str, &'a str),
    MemXor(usize, &'a str),
}

impl Key {
    pub(crate) fn as_ref(&self) -> KeyRef<'_> {
        match self {
            Key::Call(dir, p) => KeyRef::Call(*dir, *p),
            Key::Update(var, op, e) => KeyRef::Update(*var, *op, e.as_str()),
            Key::WideXor(lo, ord, a, b) => KeyRef::WideXor(*lo, *ord, a.as_str(), b.as_str()),
            Key::MemXor(var, addr) => KeyRef::MemXor(*var, addr.as_str()),
        }
    }

    pub(crate) fn inverse_ref(&self) -> KeyRef<'_> {
        match self {
            Key::Call(dir, p) => KeyRef::Call(dir.flip(), *p),
            Key::Update(var, op, e) => KeyRef::Update(*var, invert::op(*op), e.as_str()),
            Key::WideXor(lo, ord, a, b) => KeyRef::WideXor(*lo, *ord, a.as_str(), b.as_str()),
            Key::MemXor(var, addr) => KeyRef::MemXor(*var, addr.as_str()),
        }
    }
}

pub(crate) enum StepKind<'f> {
    Call(&'f Footprint),
    Update {
        var: usize,
        reads: Vec<usize>,
    },
    WideXor {
        lo: usize,
        reads: Vec<usize>,
    },
    MemXor {
        var: usize,
        reads: Vec<usize>,
        mem_reads: Words,
    },
}

pub(crate) struct Step<'f> {
    pub(crate) key: Key,
    pub(crate) kind: StepKind<'f>,
    pub(crate) len: usize,
}

impl Step<'_> {
    pub(crate) fn touches(&self, w: usize) -> bool {
        match &self.kind {
            StepKind::Call(f) => f.reads.contains(&w) || f.writes.contains(&w),
            StepKind::Update { var, reads } | StepKind::MemXor { var, reads, .. } => {
                w == *var || reads.binary_search(&w).is_ok()
            }
            StepKind::WideXor { lo, reads } => {
                w == *lo || w == *lo + 1 || reads.binary_search(&w).is_ok()
            }
        }
    }

    pub(crate) fn mem_kept(&self, written: &Words) -> bool {
        match &self.kind {
            StepKind::Call(f) => written.disjoint(&f.mem.reads),
            StepKind::MemXor { mem_reads, .. } => written.disjoint(mem_reads),
            StepKind::Update { .. } | StepKind::WideXor { .. } => true,
        }
    }

    pub(crate) fn loops(&self) -> bool {
        match &self.kind {
            StepKind::Call(f) => f.loops,
            StepKind::Update { .. } | StepKind::WideXor { .. } | StepKind::MemXor { .. } => false,
        }
    }

    pub(crate) fn opt_id(&self) -> bool {
        matches!(
            self.kind,
            StepKind::WideXor { .. } | StepKind::MemXor { .. }
        )
    }

    pub(crate) fn add_writes(&self, between: &mut BTreeSet<usize>, words: &mut Words) {
        match &self.kind {
            StepKind::Call(f) => {
                between.extend(&f.writes);
                words.add(&f.mem.writes);
            }
            StepKind::Update { var, .. } | StepKind::MemXor { var, .. } => {
                between.insert(*var);
            }
            StepKind::WideXor { lo, .. } => {
                between.insert(*lo);
                between.insert(*lo + 1);
            }
        }
    }

    pub(crate) fn vars(&self) -> Vec<usize> {
        match &self.kind {
            StepKind::Call(f) => f.writes.iter().copied().collect(),
            StepKind::Update { var, .. } | StepKind::MemXor { var, .. } => vec![*var],
            StepKind::WideXor { lo, .. } => vec![*lo, *lo + 1],
        }
    }

    pub(crate) fn mem(&self) -> Vec<(u64, u64)> {
        match &self.kind {
            StepKind::Call(f) => f.mem.writes.ranges().unwrap_or_default().to_vec(),
            StepKind::Update { .. } | StepKind::WideXor { .. } | StepKind::MemXor { .. } => {
                Vec::new()
            }
        }
    }
}

type WideXorSlot = Option<(usize, bool, String, String, Vec<usize>)>;

pub(crate) struct Candidates {
    calls: HashMap<usize, u8>,
    updates: HashMap<usize, u8>,
    mem_xors: HashMap<usize, u8>,
    wide_xors: Vec<WideXorSlot>,
    wide_owned: Vec<bool>,
}

fn has_update_pair(mask: u8, op: UpdateOp) -> bool {
    match op {
        UpdateOp::Add | UpdateOp::Sub => (mask & UPD_ADD_SUB) == UPD_ADD_SUB,
        UpdateOp::Rotl | UpdateOp::Rotr => (mask & UPD_ROT) == UPD_ROT,
        UpdateOp::Xor => (mask & UPD_XOR2) != 0,
    }
}

fn find_wide_xors(
    vars: &Vars,
    ns: &[Node<'_>],
) -> Result<(Vec<WideXorSlot>, Vec<bool>, bool), String> {
    let mut raw: Vec<WideXorSlot> = vec![None; ns.len()];
    let mut counts: HashMap<(usize, bool, String, String), usize> = HashMap::new();
    let mut k = 0;
    while k + 1 < ns.len() {
        if let (Node::Instr(i0), Node::Instr(i1)) = (&ns[k], &ns[k + 1])
            && let Some((lo, a, b, reads)) = wide_xor_spec(i0, i1, vars)?
        {
            let first = match i0 {
                Instr::Update { src, .. } => vars.get(*src)?,
                _ => unreachable!(),
            };
            let ord = first == lo;
            *counts.entry((lo, ord, a.clone(), b.clone())).or_insert(0) += 1;
            raw[k] = Some((lo, ord, a, b, reads));
            k += 2;
            continue;
        }
        k += 1;
    }
    let mut owned = vec![false; ns.len()];
    let mut any = false;
    for k in 0..ns.len() {
        let keep = raw[k].as_ref().is_some_and(|(lo, ord, a, b, _)| {
            counts
                .get(&(*lo, *ord, a.clone(), b.clone()))
                .copied()
                .unwrap_or(0)
                >= 2
        });
        if keep {
            owned[k + 1] = true;
            any = true;
        } else {
            raw[k] = None;
        }
    }
    Ok((raw, owned, any))
}

impl Candidates {
    pub(crate) fn of(vars: &Vars, ns: &[Node<'_>]) -> Result<Option<Candidates>, String> {
        let (wide_xors, wide_owned, mut any) = find_wide_xors(vars, ns)?;
        let mut calls: HashMap<usize, u8> = HashMap::new();
        let mut updates: HashMap<usize, u8> = HashMap::new();
        let mut mem_xors: HashMap<usize, u8> = HashMap::new();
        for (k, n) in ns.iter().enumerate() {
            if wide_xors[k].is_some() || wide_owned[k] {
                continue;
            }
            match n {
                Node::Instr(Instr::Call { dir, proc, .. }) => {
                    let bit = match dir {
                        Dir::Forward => CALL_FWD,
                        Dir::Backward => CALL_BWD,
                    };
                    let entry = calls.entry(*proc).or_insert(0);
                    *entry |= bit;
                    if *entry == CALL_BOTH {
                        any = true;
                    }
                }
                Node::Instr(Instr::Update {
                    e: Expr::Lit(0), ..
                }) => {}
                Node::Instr(Instr::Update { op, src, .. }) => {
                    let var = vars.get(*src)?;
                    let entry = updates.entry(var).or_insert(0);
                    match op {
                        UpdateOp::Add => *entry |= UPD_ADD,
                        UpdateOp::Sub => *entry |= UPD_SUB,
                        UpdateOp::Rotl => *entry |= UPD_ROTL,
                        UpdateOp::Rotr => *entry |= UPD_ROTR,
                        UpdateOp::Xor => {
                            if (*entry & UPD_XOR1) != 0 {
                                *entry |= UPD_XOR2;
                            } else {
                                *entry |= UPD_XOR1;
                            }
                        }
                    }
                    if has_update_pair(*entry, *op) {
                        any = true;
                    }
                }
                Node::Instr(Instr::Mem {
                    op: MemOp::Xor,
                    src,
                    addr,
                    ..
                }) if !addr.can_assert() => {
                    let var = vars.get(*src)?;
                    let entry = mem_xors.entry(var).or_insert(0);
                    if *entry == 0 {
                        *entry = 1;
                    } else {
                        *entry = 2;
                        any = true;
                    }
                }
                _ => {}
            }
        }
        Ok(any.then_some(Candidates {
            calls,
            updates,
            mem_xors,
            wide_xors,
            wide_owned,
        }))
    }

    fn has_call(&self, proc: usize) -> bool {
        self.calls.get(&proc).copied().unwrap_or(0) == CALL_BOTH
    }

    fn has_update(&self, var: usize, op: UpdateOp) -> bool {
        let mask = self.updates.get(&var).copied().unwrap_or(0);
        has_update_pair(mask, op)
    }

    fn has_mem_xor(&self, var: usize) -> bool {
        self.mem_xors.get(&var).copied().unwrap_or(0) >= 2
    }
}

fn call(facts: &Facts, dir: Dir, proc: usize) -> Option<Step<'_>> {
    let f = facts.get(proc);
    let words = f.mem.writes.count()?;
    let inside = f
        .mem
        .writes
        .ranges()?
        .iter()
        .all(|&(_, hi)| hi <= facts.msize);
    let most = if f.loops { LOOP_MOST } else { MOST };
    let n = f.writes.len();
    let fits = n <= most || (n <= BULK_MOST && n as u64 <= facts.work[proc]);
    (!f.io && fits && words <= MEM_MOST && inside).then_some(Step {
        key: Key::Call(dir, proc),
        kind: StepKind::Call(f),
        len: 1,
    })
}

fn expr_reads(e: &Expr, vars: &Vars) -> Result<Vec<usize>, String> {
    let mut reads = Vec::new();
    let mut bad = None;
    e.each_value(&mut |v| match vars.get(v) {
        Ok(k) => reads.push(k),
        Err(why) => bad = Some(why),
    });
    if let Some(why) = bad {
        return Err(why);
    }
    reads.sort_unstable();
    reads.dedup();
    Ok(reads)
}

pub(crate) fn step<'f>(
    facts: &'f Facts,
    vars: &Vars,
    cand: &mut Candidates,
    ns: &[Node<'_>],
    k: usize,
) -> Result<Option<Step<'f>>, String> {
    if let Some((lo, ord, a, b, reads)) = cand.wide_xors[k].take() {
        return Ok(Some(Step {
            key: Key::WideXor(lo, ord, a, b),
            kind: StepKind::WideXor { lo, reads },
            len: 2,
        }));
    }
    if cand.wide_owned[k] {
        return Ok(None);
    }
    Ok(match &ns[k] {
        Node::Instr(Instr::Call { dir, proc, .. }) if cand.has_call(*proc) => {
            call(facts, *dir, *proc)
        }
        Node::Instr(Instr::Update {
            e: Expr::Lit(0), ..
        }) => None,
        Node::Instr(Instr::Update { op, src, e, .. }) => {
            let var = vars.get(*src)?;
            if !cand.has_update(var, *op) {
                return Ok(None);
            }
            let reads = expr_reads(e, vars)?;
            Some(Step {
                key: Key::Update(var, *op, c(e, vars)?),
                kind: StepKind::Update { var, reads },
                len: 1,
            })
        }
        Node::Instr(Instr::Mem {
            op: MemOp::Xor,
            src,
            addr,
            ..
        }) if !addr.can_assert() => {
            let var = vars.get(*src)?;
            if !cand.has_mem_xor(var) {
                return Ok(None);
            }
            let reads = expr_reads(addr, vars)?;
            if reads.binary_search(&var).is_ok() {
                return Ok(None);
            }
            let mem_reads = span(ns, k, vars, *src, addr);
            Some(Step {
                key: Key::MemXor(var, c(addr, vars)?),
                kind: StepKind::MemXor {
                    var,
                    reads,
                    mem_reads,
                },
                len: 1,
            })
        }
        _ => None,
    })
}
