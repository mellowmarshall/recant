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
//! (`local`), with the same verdict. A diagnostic-only pass that reads only
//! block links uses [`check_links`] and [`CheckedLinks`].

use crate::charge::{Lifetimes, Pos};
use crate::ids::IdMap;
use crate::ir::{Instr, Label, Link, Module, Proc, Value};
use std::fmt;
use std::sync::Arc;

mod defined;
mod local;
mod slots;

use defined::DefinedSet;
pub use local::{Kept, Path, Whole};
pub(crate) use slots::BlockTouched;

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
    pub lifetimes: Vec<Arc<Lifetimes>>,
    pub(crate) value_cap: Option<usize>,
    pub(crate) active_slots: Option<(Vec<usize>, Vec<bool>)>,
    pub(crate) block_touched: Vec<BlockTouched>,
}

/// Block and link metadata of a well-formed procedure, without per-value
/// lifetimes or execution-only tables.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcLinks {
    /// The block each label lands on (its head).
    pub heads: Landing,
    /// The block that jumps to each label (its tail).
    pub tails: Landing,
    /// The block with the `begin` head.
    pub begin: usize,
    /// The block with the `end` tail.
    pub end: usize,
}

/// A well-formed module, with what the check found out. Only [`check`] and
/// [`Kept::recheck`] make one.
#[derive(Clone, Debug)]
pub struct Checked<'m> {
    pub(crate) module: &'m Module,
    pub(crate) procs: Vec<Arc<ProcInfo>>,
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

/// A well-formed module carrying block and link metadata only. Only
/// [`check_links`] makes one.
#[derive(Clone, Debug)]
pub struct CheckedLinks<'m> {
    pub(crate) module: &'m Module,
    pub(crate) procs: Vec<ProcLinks>,
    pub(crate) main: ProcLinks,
}

impl<'m> CheckedLinks<'m> {
    /// The module.
    pub fn module(&self) -> &'m Module {
        self.module
    }

    /// Every procedure with its block links: the table, then `main`.
    pub fn procs(&self) -> impl Iterator<Item = (&'m Proc, &ProcLinks)> {
        let m = self.module;
        m.procs
            .iter()
            .chain([&m.main])
            .zip(self.procs.iter().chain([&self.main]))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ProcFlow<'a> {
    pub(crate) heads: &'a Landing,
    pub(crate) tails: &'a Landing,
    pub(crate) begin: usize,
    pub(crate) end: usize,
}

pub(crate) trait CheckedFlow {
    fn module(&self) -> &Module;
    fn proc_flow(&self, proc: Option<usize>) -> ProcFlow<'_>;
}

impl CheckedFlow for Checked<'_> {
    fn module(&self) -> &Module {
        self.module
    }

    fn proc_flow(&self, proc: Option<usize>) -> ProcFlow<'_> {
        let info = match proc {
            Some(p) => &*self.procs[p],
            None => &*self.main,
        };
        ProcFlow {
            heads: &info.heads,
            tails: &info.tails,
            begin: info.begin,
            end: info.end,
        }
    }
}

impl CheckedFlow for CheckedLinks<'_> {
    fn module(&self) -> &Module {
        self.module
    }

    fn proc_flow(&self, proc: Option<usize>) -> ProcFlow<'_> {
        let info = match proc {
            Some(p) => &self.procs[p],
            None => &self.main,
        };
        ProcFlow {
            heads: &info.heads,
            tails: &info.tails,
            begin: info.begin,
            end: info.end,
        }
    }
}

/// Check every procedure of `m`.
pub fn check(m: &Module) -> Result<Checked<'_>, Vec<WfError>> {
    let (procs, main) = check_all::<Full>(m)?;
    Ok(Checked {
        module: m,
        procs,
        main,
    })
}

/// Check every procedure of `m` using the full well-formedness walk without
/// building per-value lifetime or execution tables.
pub fn check_links(m: &Module) -> Result<CheckedLinks<'_>, Vec<WfError>> {
    let (procs, main) = check_all::<LinksOnly>(m)?;
    Ok(CheckedLinks {
        module: m,
        procs,
        main,
    })
}

type CheckedParts<T> = (Vec<T>, T);

fn check_all<M: Mode>(m: &Module) -> Result<CheckedParts<M::Out>, Vec<WfError>> {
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
        match Walk::<M>::new(m, p).run() {
            Ok(i) => infos.push(i),
            Err(e) => errs.extend(e),
        }
    }
    let main = infos.pop();
    match main {
        Some(main) if errs.is_empty() => Ok((infos, main)),
        _ => Err(errs),
    }
}

trait Mode: Sized {
    type Live: Copy;
    type Out;

    fn new(blocks: usize) -> Self;
    fn live_pos(at: Pos) -> Self::Live;
    fn record(&mut self, block: usize, v: Value, def: Self::Live, last_use: Pos);
    fn seal(&mut self, block: usize);
    fn finish(
        self,
        p: &Proc,
        width: usize,
        is_main: bool,
        links: ProcLinks,
        defined: &DefinedSet,
    ) -> Self::Out;
}

struct Full(Vec<Lifetimes>);

impl Mode for Full {
    type Live = Pos;
    type Out = Arc<ProcInfo>;

    fn new(blocks: usize) -> Self {
        Self((0..blocks).map(Lifetimes::of).collect())
    }

    #[inline]
    fn live_pos(at: Pos) -> Pos {
        at
    }

    #[inline]
    fn record(&mut self, block: usize, v: Value, def: Pos, last_use: Pos) {
        self.0[block].record(v, def, last_use);
    }

    fn seal(&mut self, block: usize) {
        let ls = std::mem::take(&mut self.0[block]);
        self.0[block] = ls.sorted();
    }

    fn finish(
        self,
        p: &Proc,
        width: usize,
        is_main: bool,
        links: ProcLinks,
        defined: &DefinedSet,
    ) -> Arc<ProcInfo> {
        let values = defined.len();
        let max_id = defined.max_id();
        let active = slots::active_slots(p, width, is_main);
        let block_touched = p
            .blocks
            .iter()
            .map(|b| slots::block_touched_for(b, width, &active))
            .collect();
        Arc::new(ProcInfo {
            heads: links.heads,
            tails: links.tails,
            begin: links.begin,
            end: links.end,
            values,
            lifetimes: self.0.into_iter().map(Arc::new).collect(),
            value_cap: slots::dense_cap(values, max_id),
            active_slots: active,
            block_touched,
        })
    }
}

struct LinksOnly;

impl Mode for LinksOnly {
    type Live = ();
    type Out = ProcLinks;

    fn new(_blocks: usize) -> Self {
        Self
    }

    #[inline]
    fn live_pos(_at: Pos) {}

    #[inline]
    fn record(&mut self, _block: usize, _v: Value, _def: (), _last_use: Pos) {}

    #[inline]
    fn seal(&mut self, _block: usize) {}

    fn finish(
        self,
        _p: &Proc,
        _width: usize,
        _is_main: bool,
        links: ProcLinks,
        _defined: &DefinedSet,
    ) -> ProcLinks {
        links
    }
}

struct Walk<'a, M: Mode> {
    width: usize,
    procs: usize,
    is_main: bool,
    p: &'a Proc,
    errs: Vec<(Option<usize>, String)>,
    defined: DefinedSet,
    mode: M,
    live: IdMap<Value, M::Live>,
    block: usize,
}

impl<'a, M: Mode> Walk<'a, M> {
    fn new(m: &Module, p: &'a Proc) -> Self {
        Self {
            width: m.vars.len(),
            procs: m.procs.len(),
            is_main: std::ptr::eq(p, &m.main),
            p,
            errs: Vec::new(),
            defined: DefinedSet::default(),
            mode: M::new(p.blocks.len()),
            live: IdMap::default(),
            block: 0,
        }
    }

    fn err(&mut self, msg: String) {
        self.errs.push((Some(self.block), msg));
    }

    fn run(mut self) -> Result<M::Out, Vec<WfError>> {
        let (heads, tails, ends) = self.links();
        for b in 0..self.p.blocks.len() {
            self.block_lin(b);
        }
        if let [Some(begin), Some(end)] = ends {
            let mut rs = Vec::new();
            crate::regions::check(self.p, &heads, begin, &mut rs);
            self.errs.extend(rs.into_iter().map(|(b, m)| (Some(b), m)));
            if self.errs.is_empty() {
                let links = ProcLinks {
                    heads,
                    tails,
                    begin,
                    end,
                };
                return Ok(self.mode.finish(
                    self.p,
                    self.width,
                    self.is_main,
                    links,
                    &self.defined,
                ));
            }
        }
        Err(self.errors())
    }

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

    fn arity(&mut self, link: &Link) {
        if link.values().len() != self.width {
            self.err(format!(
                "a link passes {} values, not {}",
                link.values().len(),
                self.width
            ));
        }
    }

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

    #[inline]
    fn define(&mut self, v: Value, at: Pos) {
        if !self.defined.insert(v) {
            self.err(format!("%{} is defined twice", v.0));
        }
        self.live.insert(v, M::live_pos(at));
    }

    #[inline]
    fn consume(&mut self, v: Value, at: Pos) {
        match self.live.remove(&v) {
            Some(def) => self.mode.record(self.block, v, def, at),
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
        self.mode.seal(b);
        let mut left: Vec<u32> = self.live.keys().map(|v| v.0).collect();
        left.sort_unstable();
        for v in left {
            self.err(format!("%{v} is never consumed"));
        }
    }
}
