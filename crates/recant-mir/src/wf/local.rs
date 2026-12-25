//! The incremental check (issue #189): a candidate that changes some blocks
//! of one procedure of a checked module is checked on those blocks only,
//! with the verdict and the [`Checked`] that [`super::check`] gives.
//!
//! **The model** ([`model`], the one check that decides the path): the
//! candidate has the base's number of store variables and of table
//! procedures, its other procedures' blocks are the base's, the changed
//! procedure has as many blocks, and each block
//! that differs keeps its head's and tail's shape (the kind of link, its
//! labels and, for a fork, its region; a fork's condition and every
//! link's values may change). Outside it the whole check runs, with the
//! reason ([`Whole`]).
//!
//! **The facts kept**, from the base's check, that the local check relies
//! on: the base is well formed (a [`Kept`] is made only from a
//! [`Checked`]), so its other procedures, which the model finds unchanged,
//! keep their [`ProcInfo`]s; and in the changed procedure:
//!
//! 1. the label maps, `begin` and `end` and the structure: they read only
//!    the links' shapes, which the model keeps, so they are the base's,
//!    and so is every rule of `links` but the arity, and the whole of
//!    [`crate::regions`];
//! 2. the lifetimes: in a well-formed procedure every defined value is
//!    consumed once, in its own block, so each block's lifetimes are its
//!    defined values. So the unchanged blocks keep theirs, and the values
//!    they define are those of the kept index (each value's block, built
//!    from the lifetimes when a candidate is first checked against this
//!    module) whose block is not a changed one;
//! 3. the per-block rules (linearity, reads, call targets and arity, and
//!    the arity of each link) read one block only, so the unchanged
//!    blocks keep them.
//!
//! **The next base** ([`Kept::next`], issue #192): a candidate that is
//! kept becomes the module the next candidates are checked against. Its
//! [`Kept`] shares the candidate's module (no copy), and each value index
//! of the old one that is built: as it is for a procedure whose
//! [`ProcInfo`] is the same, and else updated on the blocks whose
//! lifetimes are not the same `Arc` ([`moved`]), which gives
//! [`defining_blocks`] of the new procedure exactly (both are well formed,
//! so each value is defined in one block). The update is made when the
//! index is first needed, not when the next base is made (issue #226:
//! every costed candidate makes one, and most are not kept). It is updated
//! in place when the next base holds the old index alone, as it does once
//! the old base and its other candidates are dropped; else on a copy
//! (issue #288: a pass that keeps most candidates copied the whole index
//! for each).
//!
//! So the candidate is well formed exactly when each changed block passes
//! the per-block rules and its links' arity, the changed blocks define no
//! value twice among them, and none of their values is defined by an
//! unchanged block.

use super::walk::Walk;
use super::{Checked, Full, ProcInfo, WfError, slots};
use crate::charge::Lifetimes;
use crate::ir::{Block, Link, Module, Proc, Value};
use recant_meter::Once;
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

/// What the check of a well-formed module found out, kept to check a
/// candidate that changes some blocks of one procedure ([`Kept::recheck`]).
#[derive(Clone)]
pub struct Kept {
    /// The module.
    base: Arc<Module>,
    /// Its table's procedures, then `main`.
    infos: Vec<Arc<ProcInfo>>,
    /// The block that defines each value, by procedure (as `infos`), built
    /// when first needed (and shared by the clones, and by the next base
    /// for a procedure that it keeps).
    index: Vec<Arc<Index>>,
}

/// The block that defines each value of a procedure, as runs of
/// consecutive values (#2094): each run's first value, length and block,
/// by first value. A block defines its head's values and one value per
/// instruction result, which the lowering numbers in order, so the runs
/// grow with the instructions, not with the values: a map of every value
/// to its block took most of `build --opt`'s memory.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Defs(Vec<(u32, u32, usize)>);

impl Defs {
    /// The table of `runs`, which do not overlap (a well-formed procedure
    /// defines each value once).
    fn of(runs: impl IntoIterator<Item = (u32, u32, usize)>) -> Defs {
        let mut all: Vec<_> = runs.into_iter().collect();
        all.sort_unstable_by_key(|r| r.0);
        let mut out: Vec<(u32, u32, usize)> = Vec::with_capacity(all.len());
        for r in all {
            match out.last_mut() {
                Some(l) if l.2 == r.2 && l.0.checked_add(l.1) == Some(r.0) => l.1 += r.1,
                _ => out.push(r),
            }
        }
        out.shrink_to_fit();
        Defs(out)
    }

    /// The block that defines `v`.
    fn get(&self, v: Value) -> Option<usize> {
        let k = self.0.partition_point(|r| r.0 <= v.0).checked_sub(1)?;
        let r = &self.0[k];
        (v.0 - r.0 < r.1).then_some(r.2)
    }
}

/// The runs of values block `b` defines.
fn spans(b: usize, ls: &Lifetimes) -> impl Iterator<Item = (u32, u32, usize)> + '_ {
    ls.spans().map(move |(v, n)| (v, n, b))
}

/// The block that defines each value of a procedure (fact 2), built when
/// first needed ([`Index::get`]).
#[derive(Default)]
struct Index {
    built: Once<Arc<Defs>>,
    /// The built index of the procedure of the base this one is the next
    /// base of, with that procedure's info, to update it from ([`moved`]);
    /// taken when this index is built.
    from: Mutex<Option<(Arc<Defs>, Arc<ProcInfo>)>>,
}

impl Index {
    /// The index of `info`'s procedure: updated from [`Index::from`], else
    /// built from its lifetimes.
    fn get(&self, info: &ProcInfo) -> &Defs {
        self.built.get_or_init(|| {
            let from = self
                .from
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take();
            Arc::new(match from {
                // in place when no other index shares it (module docs)
                Some((ix, old)) => moved(Arc::unwrap_or_clone(ix), &old, info),
                None => defining_blocks(info),
            })
        })
    }
}

impl fmt::Debug for Kept {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Kept")
            .field("base", &self.base)
            .field("infos", &self.infos)
            .finish_non_exhaustive()
    }
}

/// Why a candidate is checked whole: it is outside the model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whole {
    /// The number of store variables differs.
    Vars,
    /// The number of table procedures differs, or the procedure is not in
    /// the table.
    Procs,
    /// Another procedure differs.
    Others,
    /// The procedure's number of blocks differs.
    Blocks,
    /// A changed block's head or tail has another shape.
    Shape,
}

/// How a candidate was checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Path {
    /// On its changed blocks, this many.
    Local(usize),
    /// Whole, and why.
    Whole(Whole),
}

impl Checked<'_> {
    /// What the check found out, to check candidates against this module.
    pub fn kept(&self) -> Kept {
        let infos = self.infos();
        Kept {
            base: Arc::new(self.module.clone()),
            index: infos.iter().map(|_| Arc::default()).collect(),
            infos,
        }
    }

    /// Its table's procedures' infos, then `main`'s.
    fn infos(&self) -> Vec<Arc<ProcInfo>> {
        self.procs.iter().chain([&self.main]).cloned().collect()
    }
}

/// The procedure at `proc` (`None` is `main`) of `m`.
fn at(m: &Module, proc: Option<usize>) -> Option<&Proc> {
    match proc {
        Some(i) => m.procs.get(i),
        None => Some(&m.main),
    }
}

/// Do two links have the same shape: kind, labels and region?
fn same_shape(a: &Link, b: &Link) -> bool {
    match (a, b) {
        (Link::Ends(_), Link::Ends(_)) => true,
        (Link::Jump(x, _), Link::Jump(y, _)) => x == y,
        (Link::Fork(f), Link::Fork(g)) => f.region == g.region && f.labels == g.labels,
        _ => false,
    }
}

/// The blocks of every procedure of `m` but the one at `proc` (the table,
/// then `main`).
fn others(m: &Module, proc: Option<usize>) -> impl Iterator<Item = &Vec<Arc<Block>>> {
    let i = proc.unwrap_or(m.procs.len());
    let all = m.procs.iter().chain([&m.main]).enumerate();
    all.filter(move |(j, _)| *j != i).map(|(_, p)| &p.blocks)
}

/// The model: the blocks of the procedure at `proc` in which `m` differs
/// from `base`, or why `m` is outside the model.
fn model(base: &Module, m: &Module, proc: Option<usize>) -> Result<Vec<usize>, Whole> {
    if base.vars.len() != m.vars.len() {
        return Err(Whole::Vars);
    }
    let (Some(old), Some(new)) = (at(base, proc), at(m, proc)) else {
        return Err(Whole::Procs);
    };
    if base.procs.len() != m.procs.len() {
        return Err(Whole::Procs);
    }
    if !others(base, proc).eq(others(m, proc))
        || !base
            .procs
            .iter()
            .chain([&base.main])
            .map(|p| &p.borrowed)
            .eq(m.procs.iter().chain([&m.main]).map(|p| &p.borrowed))
    {
        return Err(Whole::Others);
    }
    if old.blocks.len() != new.blocks.len() {
        return Err(Whole::Blocks);
    }
    let mut changed = Vec::new();
    for (k, (a, b)) in old.blocks.iter().zip(&new.blocks).enumerate() {
        if a != b {
            if !same_shape(&a.head, &b.head) || !same_shape(&a.tail, &b.tail) {
                return Err(Whole::Shape);
            }
            changed.push(k);
        }
    }
    Ok(changed)
}

/// The block that defines each value of a well-formed procedure, from its
/// lifetimes (fact 2).
fn defining_blocks(info: &ProcInfo) -> Defs {
    Defs::of(
        info.lifetimes
            .iter()
            .enumerate()
            .flat_map(|(b, ls)| spans(b, ls)),
    )
}

/// [`defining_blocks`] of `new`, from `out`, that of `old`: the two are
/// well formed, with as many blocks, and each block whose lifetimes are
/// the same `Arc` in both defines the same values. The runs of `out` in a
/// block that differs are exactly the values `old`'s block defines.
fn moved(out: Defs, old: &ProcInfo, new: &ProcInfo) -> Defs {
    let differ: Vec<bool> = old
        .lifetimes
        .iter()
        .zip(&new.lifetimes)
        .map(|(a, b)| !Arc::ptr_eq(a, b))
        .collect();
    let kept = out.0.into_iter().filter(|r| !differ[r.2]);
    let added = new
        .lifetimes
        .iter()
        .enumerate()
        .filter(|(k, _)| differ[*k])
        .flat_map(|(k, ls)| spans(k, ls));
    Defs::of(kept.chain(added))
}

impl Kept {
    /// What the check `c` of the module `m` found out, as
    /// [`Checked::kept`] gives, sharing `m` (no copy) and this base's
    /// value indices that are built (module docs: the next base).
    ///
    /// # Panics
    ///
    /// When `c` is not the check of `m` itself.
    pub fn next(&self, c: &Checked, m: Arc<Module>) -> Kept {
        assert!(std::ptr::eq(c.module, &*m), "`c` checks `m`");
        let infos = c.infos();
        let index = infos
            .iter()
            .enumerate()
            .map(|(j, new)| {
                let (Some(old), Some(ix)) = (self.infos.get(j), self.index.get(j)) else {
                    return Arc::default();
                };
                if Arc::ptr_eq(old, new) {
                    return Arc::clone(ix);
                }
                let from = ix
                    .built
                    .get()
                    .filter(|_| old.lifetimes.len() == new.lifetimes.len());
                Arc::new(Index {
                    built: Once::new(),
                    from: Mutex::new(from.map(|ix| (Arc::clone(ix), Arc::clone(old)))),
                })
            })
            .collect();
        Kept {
            base: m,
            infos,
            index,
        }
    }

    /// Check `m` as a candidate that changes the procedure at `proc`
    /// (`None` is `main`) of the kept module: the verdict and the
    /// [`Checked`] of [`super::check`] (on a refusal, the errors may name
    /// other places), and the path taken.
    pub fn recheck<'m>(
        &self,
        m: &'m Module,
        proc: Option<usize>,
    ) -> (Result<Checked<'m>, Vec<WfError>>, Path) {
        match model(&self.base, m, proc) {
            Ok(changed) => (self.local(m, proc, &changed), Path::Local(changed.len())),
            Err(why) => (super::check(m), Path::Whole(why)),
        }
    }

    /// The check of `m`'s `changed` blocks of the procedure at `proc`, in
    /// the model.
    fn local<'m>(
        &self,
        m: &'m Module,
        proc: Option<usize>,
        changed: &[usize],
    ) -> Result<Checked<'m>, Vec<WfError>> {
        let i = proc.unwrap_or(m.procs.len());
        let Some(new) = at(m, proc) else {
            unreachable!("the model has the procedure");
        };
        let info = &self.infos[i];
        let mut w = Walk::<Full>::new(m, new);
        for &k in changed {
            w.block = k;
            w.arity(&new.blocks[k].head);
            w.arity(&new.blocks[k].tail);
            w.block_lin(k);
        }
        let index = self.index[i].get(info);
        let mut twice: Vec<(Value, usize)> = w
            .defined
            .iter()
            .filter_map(|v| index.get(v).map(|b| (v, b)))
            .filter(|(_, b)| !changed.contains(b))
            .collect();
        twice.sort_unstable();
        for (v, b) in twice {
            w.errs.push((Some(b), format!("%{} is defined twice", v.0)));
        }
        if !w.errs.is_empty() {
            return Err(w.errors());
        }
        let mut lifetimes = info.lifetimes.clone();
        let mut values = info.values;
        for &k in changed {
            let new = std::mem::take(&mut w.mode.0[k]);
            values = values - lifetimes[k].len() + new.len();
            lifetimes[k] = Arc::new(new);
        }
        let max_id = if values == 0 {
            None
        } else if values > slots::MAX_DENSE_CAP {
            Some(values - 1)
        } else if let Some(old_max) = info.value_cap.and_then(|c| c.checked_sub(1))
            && changed
                .iter()
                .all(|&k| !info.lifetimes[k].contains_key(&Value(old_max as u32)))
        {
            let new_max = w.defined.max_id().unwrap_or(0);
            Some(old_max.max(new_max))
        } else {
            lifetimes
                .iter()
                .flat_map(|ls| ls.keys())
                .map(|v| v.0 as usize)
                .max()
        };
        let value_cap = slots::dense_cap(values, max_id);
        let active_slots = slots::active_slots(new, m.vars.len(), proc.is_none());
        let block_touched = if active_slots == info.active_slots {
            let mut bt = info.block_touched.clone();
            for &k in changed {
                bt[k] = slots::block_touched_for(&new.blocks[k], m.vars.len(), &active_slots);
            }
            bt
        } else {
            new.blocks
                .iter()
                .map(|b| slots::block_touched_for(b, m.vars.len(), &active_slots))
                .collect()
        };
        let mut infos = self.infos.clone();
        infos[i] = Arc::new(ProcInfo {
            heads: info.heads.clone(),
            tails: info.tails.clone(),
            begin: info.begin,
            end: info.end,
            values,
            lifetimes,
            value_cap,
            active_slots,
            block_touched,
        });
        let main = infos.pop().expect("main");
        Ok(Checked {
            module: m,
            procs: infos,
            main,
        })
    }
}
