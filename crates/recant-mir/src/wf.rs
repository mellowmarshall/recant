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
#![doc = "the check also gives each value its [`Lifetime`](crate::charge::Lifetime). A candidate that"]
//! changes some blocks of a checked module is checked by [`Kept::recheck`]
//! (`local`), with the same verdict. A diagnostic-only pass that reads only
//! block links uses [`check_links`] and [`CheckedLinks`].

use crate::charge::{Lifetimes, Pos};
use crate::ids::IdMap;
use crate::ir::{Label, Module, Proc, Value};
use std::fmt;
use std::sync::Arc;

mod defined;
mod live;
mod local;
mod slots;
mod walk;

use defined::DefinedSet;
pub use local::{Kept, Path, Whole};
pub(crate) use slots::BlockTouched;
use walk::Walk;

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

pub(super) trait Mode: Sized {
    type Live: Copy + PartialEq;
    type Out;

    fn new(blocks: usize) -> Self;
    fn live_pos(at: Pos) -> Self::Live;
    fn record(&mut self, block: usize, v: Value, def: Self::Live, last_use: Pos);
    fn record_run(
        &mut self,
        block: usize,
        first: Value,
        len: usize,
        def: Self::Live,
        last_use: Pos,
    );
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

pub(super) struct Full(pub(super) Vec<Lifetimes>);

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

    #[inline]
    fn record_run(&mut self, block: usize, first: Value, len: usize, def: Pos, last_use: Pos) {
        self.0[block].record_run(first, len, def, last_use);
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
    fn record_run(&mut self, _blk: usize, _first: Value, _len: usize, _def: (), _last_use: Pos) {}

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
