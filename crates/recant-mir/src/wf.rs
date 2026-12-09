//! The well-formedness check of R-MIR. A procedure is well formed when:
//!
//! - **Links.** It has one `begin` head and one `end` tail. Each label is
//!   the target of exactly one tail and lands on exactly one head, and a
//!   fork never links straight to a fork. Every link, call argument list and
//!   result list has one value per store variable; every call names a
//!   procedure of the table.
//! - **SSA.** Each value is defined once in the procedure.
//! - **Linearity.** In each block, every value is consumed exactly once: an
//!   update consumes its source, a swap its two sources, a call its
//!   arguments, a memory or flag instruction its source, the tail all
//!   values still live, which are exactly the values it passes.
//!   Expressions read live values only, and neither an update's expression
//!   nor a memory instruction's address reads its source (core R-CHK).
//! - **Structure.** Control flow is structured ([`crate::regions`]).
//!
//! A checked module is a [`Checked`]: the interpreter runs only these, and
//! the check also gives each value its [`Lifetime`]. A candidate that
//! changes some blocks of a checked module is checked by [`Kept::recheck`]
//! (`local`), with the same verdict.

use crate::charge::{Lifetime, Pos};
use crate::ids::{IdHasher, IdMap};
use crate::ir::{Instr, Label, Link, Module, Proc, Value};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::hash::BuildHasherDefault;
use std::sync::Arc;

mod local;

pub use local::{Kept, Path, Whole};

/// The block on one side of each label.
type Landing = IdMap<Label, usize>;

/// A well-formedness error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WfError {
    /// The procedure.
    pub proc: String,
    /// The block, when the error is in one.
    pub block: Option<usize>,
    /// What is wrong.
    pub msg: String,
}

impl fmt::Display for WfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.block {
            Some(b) => write!(f, "{} block {b}: {}", self.proc, self.msg),
            None => write!(f, "{}: {}", self.proc, self.msg),
        }
    }
}

/// Per-block `(store_idx, link_slot)` pairs touched by a block (sorted by
/// `store_idx`); `None` falls back to moving all slots through `Env`.
pub(crate) type BlockTouched = Option<Arc<Vec<(usize, usize)>>>;

/// What the check found out about a well-formed procedure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcInfo {
    /// The block each label lands on (its head).
    pub heads: Landing,
    /// The block that jumps to each label (its tail).
    pub tails: Landing,
    /// The block with the `begin` head.
    pub begin: usize,
    /// The block with the `end` tail.
    pub end: usize,
    /// The number of values.
    pub values: usize,
    /// Each value's lifetime, by the block it lives in (a value lives in
    /// the block that defines it).
    pub lifetimes: Vec<Arc<HashMap<Value, Lifetime>>>,
    pub(crate) value_cap: Option<usize>,
    pub(crate) active_slots: Option<(Vec<usize>, Vec<bool>)>,
    pub(crate) block_touched: Vec<BlockTouched>,
}

/// A well-formed module, with what the check found out. Only [`check`]
/// makes one.
#[derive(Clone, Debug)]
pub struct Checked<'m> {
    pub(crate) module: &'m Module,
    /// The table's procedures.
    pub(crate) procs: Vec<Arc<ProcInfo>>,
    /// `main`.
    pub(crate) main: Arc<ProcInfo>,
}

impl<'m> Checked<'m> {
    /// The module.
    pub fn module(&self) -> &'m Module {
        self.module
    }

    /// Every procedure with what the check found out: the table, then
    /// `main`.
    pub fn procs(&self) -> impl Iterator<Item = (&'m Proc, &ProcInfo)> {
        let m = self.module;
        m.procs
            .iter()
            .chain([&m.main])
            .zip(self.procs.iter().chain([&self.main]).map(|i| &**i))
    }
}

/// Check every procedure of `m`.
pub fn check(m: &Module) -> Result<Checked<'_>, Vec<WfError>> {
    let mut errs = Vec::new();
    let mut infos = Vec::new();
    for p in m.procs.iter().chain([&m.main]) {
        if (!p.borrowed.is_empty() && std::ptr::eq(p, &m.main))
            || p.borrowed.iter().any(|&slot| slot >= m.vars.len())
            || p.borrowed.windows(2).any(|slots| slots[0] >= slots[1])
        {
            errs.push(WfError {
                proc: p.name.clone(),
                block: None,
                msg: "borrowed slots require a procedure and distinct store indices in order"
                    .into(),
            });
        }
        match Walk::new(m, p).run() {
            Ok(i) => infos.push(Arc::new(i)),
            Err(e) => errs.extend(e),
        }
    }
    let main = infos.pop();
    match main {
        Some(main) if errs.is_empty() => Ok(Checked {
            module: m,
            procs: infos,
            main,
        }),
        _ => Err(errs),
    }
}

/// The check of one procedure.
struct Walk<'a> {
    width: usize,
    procs: usize,
    is_main: bool,
    p: &'a Proc,
    errs: Vec<(Option<usize>, String)>,
    defined: HashSet<Value, BuildHasherDefault<IdHasher>>,
    /// The lifetimes of the values of each block.
    lifetimes: Vec<HashMap<Value, Lifetime>>,
    /// The live values of the block being checked, with where each was
    /// defined.
    live: IdMap<Value, Pos>,
    block: usize,
}

impl<'a> Walk<'a> {
    fn new(m: &Module, p: &'a Proc) -> Walk<'a> {
        Walk {
            width: m.vars.len(),
            procs: m.procs.len(),
            is_main: std::ptr::eq(p, &m.main),
            p,
            errs: Vec::new(),
            defined: HashSet::default(),
            lifetimes: vec![HashMap::new(); p.blocks.len()],
            live: IdMap::default(),
            block: 0,
        }
    }

    fn err(&mut self, msg: String) {
        self.errs.push((Some(self.block), msg));
    }

    fn run(mut self) -> Result<ProcInfo, Vec<WfError>> {
        let (heads, tails, ends) = self.links();
        for b in 0..self.p.blocks.len() {
            self.block_lin(b);
        }
        if let [Some(begin), Some(end)] = ends {
            let mut rs = Vec::new();
            crate::regions::check(self.p, &heads, begin, &mut rs);
            self.errs.extend(rs.into_iter().map(|(b, m)| (Some(b), m)));
            if self.errs.is_empty() {
                let values = self.defined.len();
                let max_id = self.defined.iter().map(|v| v.0 as usize).max();
                let active = active_slots(self.p, self.width, self.is_main);
                let block_touched = self
                    .p
                    .blocks
                    .iter()
                    .map(|b| block_touched_for(b, self.width, &active))
                    .collect();
                return Ok(ProcInfo {
                    heads,
                    tails,
                    begin,
                    end,
                    values,
                    lifetimes: self.lifetimes.into_iter().map(Arc::new).collect(),
                    value_cap: dense_cap(values, max_id),
                    active_slots: active,
                    block_touched,
                });
            }
        }
        Err(self.errors())
    }

    /// The errors found, as [`WfError`]s.
    fn errors(self) -> Vec<WfError> {
        let name = &self.p.name;
        self.errs
            .into_iter()
            .map(|(block, msg)| WfError {
                proc: name.clone(),
                block,
                msg,
            })
            .collect()
    }

    /// A link of block `self.block` passes one value per store variable.
    fn arity(&mut self, link: &Link) {
        if link.values().len() != self.width {
            self.err(format!(
                "a link passes {} values, not {}",
                link.values().len(),
                self.width
            ));
        }
    }

    /// The label maps and the `begin` and `end` blocks.
    fn links(&mut self) -> (Landing, Landing, [Option<usize>; 2]) {
        let (mut heads, mut tails) = (Landing::default(), Landing::default());
        let mut ends = [Vec::new(), Vec::new()];
        for (b, block) in self.p.blocks.iter().enumerate() {
            self.block = b;
            for (side, link, map) in [(0, &block.head, &mut heads), (1, &block.tail, &mut tails)] {
                self.arity(link);
                if let Link::Ends(_) = link {
                    ends[side].push(b);
                }
                for l in link.labels() {
                    if map.insert(*l, b).is_some() {
                        self.err(format!("L{} is used twice on the same side", l.0));
                    }
                }
            }
        }
        for (l, &h) in &heads {
            let Some(&t) = tails.get(l) else {
                self.errs
                    .push((Some(h), format!("nothing jumps to L{}", l.0)));
                continue;
            };
            let forks = [&self.p.blocks[t].tail, &self.p.blocks[h].head];
            if forks.iter().all(|k| matches!(k, Link::Fork(_))) {
                self.errs
                    .push((Some(h), format!("L{} links a fork to a fork", l.0)));
            }
        }
        for (l, &t) in &tails {
            if !heads.contains_key(l) {
                self.errs.push((Some(t), format!("L{} lands nowhere", l.0)));
            }
        }
        let one = |v: &Vec<usize>| (v.len() == 1).then(|| v[0]);
        let found = [one(&ends[0]), one(&ends[1])];
        for (side, word) in [(0, "begin"), (1, "end")] {
            if found[side].is_none() {
                self.errs.push((
                    None,
                    format!("{} `{word}` links, not one", ends[side].len()),
                ));
            }
        }
        (heads, tails, found)
    }

    fn define(&mut self, v: Value, at: Pos) {
        if !self.defined.insert(v) {
            self.err(format!("%{} is defined twice", v.0));
        }
        self.live.insert(v, at);
    }

    fn consume(&mut self, v: Value, at: Pos) {
        match self.live.remove(&v) {
            Some(def) => {
                let block = self.block;
                self.lifetimes[block].insert(
                    v,
                    Lifetime {
                        block,
                        def,
                        last_use: at,
                    },
                );
            }
            None => self.err(format!("%{} is consumed but not live", v.0)),
        }
    }

    fn read(&mut self, e: &crate::ir::Expr, not: Option<Value>) {
        let mut bad = Vec::new();
        e.each_value(&mut |v| {
            if !self.live.contains_key(&v) || Some(v) == not {
                bad.push(v);
            }
        });
        for v in bad {
            self.err(format!(
                "%{} is read but not live, or is the update's own source",
                v.0
            ));
        }
    }

    /// SSA and linearity in block `b`.
    fn block_lin(&mut self, b: usize) {
        self.block = b;
        self.live.clear();
        let block = &self.p.blocks[b];
        for v in block.head.values() {
            self.define(*v, Pos::Head);
        }
        if let Link::Fork(f) = &block.head {
            self.read(&f.cond, None);
        }
        for (k, ins) in block.body.iter().enumerate() {
            let at = Pos::Instr(k);
            match ins {
                Instr::Update { dst, src, e, .. } => {
                    self.read(e, Some(*src));
                    self.consume(*src, at);
                    self.define(*dst, at);
                }
                Instr::Swap { dst, src } => {
                    for v in [src.0, src.1] {
                        self.consume(v, at);
                    }
                    for v in [dst.0, dst.1] {
                        self.define(v, at);
                    }
                }
                Instr::Mem { dst, src, addr, .. } => {
                    self.read(addr, Some(*src));
                    self.consume(*src, at);
                    self.define(*dst, at);
                }
                Instr::Flag { dst, src, .. } => {
                    self.consume(*src, at);
                    self.define(*dst, at);
                }
                Instr::Call {
                    proc,
                    args,
                    results,
                    ..
                } => {
                    if *proc >= self.procs {
                        self.err(format!(
                            "a call of procedure {proc}, which is not in the table"
                        ));
                    }
                    if args.len() != self.width || results.len() != self.width {
                        self.err(format!("a call does not pass {} values", self.width));
                    }
                    for v in args {
                        self.consume(*v, at);
                    }
                    for v in results {
                        self.define(*v, at);
                    }
                }
            }
        }
        if let Link::Fork(f) = &block.tail {
            self.read(&f.cond, None);
        }
        for v in block.tail.values() {
            self.consume(*v, Pos::Tail);
        }
        let mut left: Vec<u32> = self.live.keys().map(|v| v.0).collect();
        left.sort_unstable();
        for v in left {
            self.err(format!("%{v} is never consumed"));
        }
    }
}

/// Maximum slot table size for `Env::Dense` (32 KiB at 8 bytes/slot); larger
/// procedures use a compact `IdMap` over only the current block's active values
/// so each run avoids multi-megabyte zeroed allocations.
const MAX_DENSE_CAP: usize = 4096;

pub(super) fn dense_cap(values: usize, max_id: Option<usize>) -> Option<usize> {
    match max_id {
        None => Some(0),
        Some(m) => {
            let cap = m + 1;
            (cap <= MAX_DENSE_CAP && m < values.saturating_mul(4).saturating_add(64)).then_some(cap)
        }
    }
}

pub(super) fn block_touched_for(
    b: &crate::ir::Block,
    width: usize,
    active: &Option<(Vec<usize>, Vec<bool>)>,
) -> Option<Arc<Vec<(usize, usize)>>> {
    let store_len = active.as_ref().map_or(width, |(slots, _)| slots.len());
    if store_len <= 16 || b.head.values().len() != width || b.tail.values().len() != width {
        return None;
    }
    if b.body.iter().any(|i| matches!(i, Instr::Call { .. })) {
        return None;
    }
    let head = b.head.values();
    let tail = b.tail.values();
    let mut touched = vec![false; store_len];
    let mut head_slot: IdMap<Value, usize> = IdMap::default();
    for st_idx in 0..store_len {
        let s = active.as_ref().map_or(st_idx, |(slots, _)| slots[st_idx]);
        if head[s] != tail[s] {
            touched[st_idx] = true;
        } else {
            head_slot.insert(head[s], st_idx);
        }
    }
    let mut mark = |v: Value| {
        if let Some(&st_idx) = head_slot.get(&v) {
            touched[st_idx] = true;
        }
    };
    if let Link::Fork(f) = &b.head {
        f.cond.each_value(&mut mark);
    }
    for ins in &b.body {
        match ins {
            Instr::Update { src, e, .. } => {
                mark(*src);
                e.each_value(&mut mark);
            }
            Instr::Mem { src, addr, .. } => {
                mark(*src);
                addr.each_value(&mut mark);
            }
            Instr::Swap { src, .. } => {
                mark(src.0);
                mark(src.1);
            }
            Instr::Flag { src, .. } => mark(*src),
            Instr::Call { .. } => {}
        }
    }
    if let Link::Fork(f) = &b.tail {
        f.cond.each_value(&mut mark);
    }
    let pairs: Vec<(usize, usize)> = (0..store_len)
        .filter(|&st_idx| touched[st_idx])
        .map(|st_idx| {
            (
                st_idx,
                active.as_ref().map_or(st_idx, |(slots, _)| slots[st_idx]),
            )
        })
        .collect();
    (pairs.len() * 2 < store_len).then(|| Arc::new(pairs))
}

pub(super) fn active_slots(
    p: &Proc,
    width: usize,
    is_main: bool,
) -> Option<(Vec<usize>, Vec<bool>)> {
    if is_main || width <= 32 {
        return None;
    }
    if p.blocks
        .iter()
        .flat_map(|b| &b.body)
        .any(|i| matches!(i, Instr::Call { .. }))
    {
        return None;
    }
    let mut active = vec![false; width];
    let mut head_slot: IdMap<Value, usize> = IdMap::default();
    for b in &p.blocks {
        head_slot.clear();
        for (s, &v) in b.head.values().iter().enumerate() {
            if b.tail.values()[s] != v {
                active[s] = true;
            } else if !active[s] {
                head_slot.insert(v, s);
            }
        }
        let mut mark = |v: Value| {
            if let Some(&s) = head_slot.get(&v) {
                active[s] = true;
            }
        };
        if let Link::Fork(f) = &b.head {
            f.cond.each_value(&mut mark);
        }
        for ins in &b.body {
            match ins {
                Instr::Update { e, .. } | Instr::Mem { addr: e, .. } => e.each_value(&mut mark),
                Instr::Swap { .. } | Instr::Flag { .. } | Instr::Call { .. } => {}
            }
        }
        if let Link::Fork(f) = &b.tail {
            f.cond.each_value(&mut mark);
        }
    }
    let slots: Vec<usize> = (0..width).filter(|&s| active[s]).collect();
    (slots.len() * 2 < width).then_some((slots, active))
}
