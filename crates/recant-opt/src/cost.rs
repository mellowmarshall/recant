//! The cost measure (issue #150): the number of R-MIR word operations
//! (updates and swaps) and the number of PISA-T instructions the backend
//! emits for the whole module (`recant_backend::compile`, the static
//! program size, every target the program reaches: `main`, each
//! procedure and each inverted procedure).
//!
//! A pass costs a candidate against the module it rewrites ([`Costed`],
//! issue #185): a candidate changes one procedure, so only the blocks of
//! that procedure's code that may change are emitted again, and the other
//! blocks' and targets' counts are kept (`recant_backend::size`, which
//! compiles the whole module where the counts kept may not be the whole
//! compile's). The candidate's well-formedness is checked on its changed
//! blocks only (`recant_mir::wf::Kept`, issue #189), with the whole
//! check's verdict. A candidate shares its unchanged blocks with the
//! module it rewrites (`recant_mir::ir::Proc`, issue #250): it copies only
//! the block it changes, and the checks find the shared blocks equal by
//! their pointer. A candidate's module is shared with its cost (an
//! `Arc`), so a kept candidate becomes the next base with no copy, and
//! with the value indices of its check updated on its changed blocks
//! only (`wf::Kept::next`, issue #192). Energy for the adiabatic target
//! is not a cost here: the pass reads no stage-2 set (#23), so no energy
//! figure, CALIBRATED or not, is a target.
//!
//! The order search (`crate::synth`) needs the cost of one step before any
//! module exists: [`estimate`] asks the backend's own instruction
//! selection (`recant_backend::select`), so no instruction count is
//! written here. The e-graph's extraction (`crate::extract`) asks the same
//! selection for one update ([`update`]).

use crate::emit;
use crate::pass::Place;
use crate::synth::{Mask, Step};
use recant_backend::regs::Layout;
use recant_backend::select::{Mode, Sel};
use recant_backend::size::{Count, Sizes};
use recant_backend::spill::V;
use recant_mir::ir::{Block, Expr, Instr, Module, Proc, UpdateOp, Value};
use recant_mir::wf;
use std::sync::Arc;

/// A module's cost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cost {
    /// R-MIR word operations: updates and swaps, in every procedure.
    pub rmir: usize,
    /// PISA-T instructions, or `None` when the backend refuses the module.
    pub pisa: Option<usize>,
}

impl Cost {
    /// Is `self` a strict improvement on `before`: neither count rises
    /// and one falls? A module the backend refuses improves on nothing
    /// that it compiles.
    pub fn improves(&self, before: &Cost) -> bool {
        let pisa_ok = match (self.pisa, before.pisa) {
            (Some(a), Some(b)) => a <= b,
            (None, Some(_)) => false,
            (_, None) => true,
        };
        let drops = self.rmir < before.rmir
            || matches!((self.pisa, before.pisa), (Some(a), Some(b)) if a < b);
        pisa_ok && self.rmir <= before.rmir && drops
    }
}

fn block_rmir(b: &Block) -> usize {
    b.body
        .iter()
        .filter(|i| matches!(i, Instr::Update { .. } | Instr::Swap { .. }))
        .count()
}

#[derive(Clone, Debug)]
struct ProcRmir {
    total: usize,
    blocks: Vec<(Arc<Block>, usize)>,
}

fn proc_rmir(p: &Proc) -> ProcRmir {
    let mut total = 0usize;
    let mut blocks = Vec::with_capacity(p.blocks.len());
    for b in &p.blocks {
        let n = block_rmir(b);
        total += n;
        blocks.push((Arc::clone(b), n));
    }
    ProcRmir { total, blocks }
}

fn all_proc_rmir(m: &Module) -> (usize, Vec<Arc<ProcRmir>>) {
    let mut total = 0usize;
    let mut out = Vec::with_capacity(m.procs.len() + 1);
    for p in m.procs.iter().chain(std::iter::once(&m.main)) {
        let pr = proc_rmir(p);
        total += pr.total;
        out.push(Arc::new(pr));
    }
    (total, out)
}

/// The R-MIR word operations of `m`.
pub fn rmir(m: &Module) -> usize {
    m.procs
        .iter()
        .chain(std::iter::once(&m.main))
        .flat_map(|p| &p.blocks)
        .map(|b| block_rmir(b))
        .sum()
}

/// The cost of a well-formed module (`None` when it is not one).
pub fn of(m: &Module) -> Option<Cost> {
    costed(m).map(|c| c.cost)
}

/// A module's cost, with its program's size by target: what a candidate
/// that changes one of its procedures is costed against
/// ([`Costed::changed`]).
#[derive(Clone, Debug)]
pub struct Costed {
    /// The cost.
    pub cost: Cost,
    /// Only the PISA-T objective needs backend sizes. A failed selection
    /// may recover on a later candidate, so distinguish it from opting out.
    count_pisa: bool,
    sizes: Option<Count>,
    /// What the module's check found out, to check a candidate.
    kept: wf::Kept,
    procs_rmir: Vec<Arc<ProcRmir>>,
}

/// [`of`], with the sizes (`None` when the module is not well formed).
pub fn costed(m: &Module) -> Option<Costed> {
    costed_for(m, true)
}

pub(crate) fn costed_for(m: &Module, count_pisa: bool) -> Option<Costed> {
    let c = wf::check(m).ok()?;
    let sizes = if count_pisa {
        Sizes::count_of(&c).ok()
    } else {
        None
    };
    Some(Costed::new(&c, sizes, c.kept(), count_pisa))
}

impl Costed {
    fn new(c: &wf::Checked, sizes: Option<Count>, kept: wf::Kept, count_pisa: bool) -> Costed {
        let (rmir, procs_rmir) = all_proc_rmir(c.module());
        Costed {
            count_pisa,
            cost: Cost {
                rmir,
                pisa: sizes.as_ref().and_then(Count::len),
            },
            sizes,
            kept,
            procs_rmir,
        }
    }

    /// The check of `m`, a candidate that changes the procedure at
    /// `place` of this module: [`wf::check`]'s verdict and result, and how
    /// it was checked (`wf::Kept::recheck`).
    pub fn check<'m>(
        &self,
        m: &'m Module,
        place: Place,
    ) -> (Result<wf::Checked<'m>, Vec<wf::WfError>>, wf::Path) {
        self.kept.recheck(m, place.index())
    }

    /// The cost of `m`, a module that differs from this one only in the
    /// procedure at `place` (`None` when `m` is not well formed): the same
    /// cost as [`costed`] gives, with only that procedure's blocks that
    /// may change emitted again when that is exact (`recant_backend::size`).
    /// The result shares `m`.
    pub fn changed(&self, m: &Arc<Module>, place: Place) -> Option<Costed> {
        self.changed_checked(m, place).map(|(c, _)| c)
    }

    pub(crate) fn changed_checked<'m>(
        &self,
        m: &'m Arc<Module>,
        place: Place,
    ) -> Option<(Costed, wf::Checked<'m>)> {
        let (res, path) = self.check(m, place);
        let c = res.ok()?;
        let sizes = match &self.sizes {
            Some(s) => s.recount(&c, place.index()).ok(),
            None if self.count_pisa => Sizes::count_of(&c).ok(),
            None => None,
        };
        let kept = self.kept.next(&c, Arc::clone(m));
        let pisa = sizes.as_ref().and_then(Count::len);
        let (rmir, procs_rmir) = if matches!(path, wf::Path::Local(_)) {
            let idx = place.index().unwrap_or(m.procs.len());
            let new_p = place.of(m);
            let old_pr = &self.procs_rmir[idx];
            let any_diff = old_pr
                .blocks
                .iter()
                .zip(&new_p.blocks)
                .any(|((ob, _), nb)| !Arc::ptr_eq(ob, nb));
            if !any_diff {
                (self.cost.rmir, self.procs_rmir.clone())
            } else {
                let mut proc_total = old_pr.total;
                let mut blocks = Vec::with_capacity(new_p.blocks.len());
                for ((ob, ob_n), nb) in old_pr.blocks.iter().zip(&new_p.blocks) {
                    if Arc::ptr_eq(ob, nb) {
                        blocks.push((Arc::clone(ob), *ob_n));
                    } else {
                        let nb_n = block_rmir(nb);
                        proc_total = proc_total - *ob_n + nb_n;
                        blocks.push((Arc::clone(nb), nb_n));
                    }
                }
                let total = self.cost.rmir - old_pr.total + proc_total;
                let mut procs_rmir = self.procs_rmir.clone();
                procs_rmir[idx] = Arc::new(ProcRmir {
                    total: proc_total,
                    blocks,
                });
                (total, procs_rmir)
            }
        } else {
            all_proc_rmir(c.module())
        };
        let costed = Costed {
            count_pisa: self.count_pisa,
            cost: Cost { rmir, pisa },
            sizes,
            kept,
            procs_rmir,
        };
        Some((costed, c))
    }
}

/// The backend's selection of one step on slot registers (each slot's
/// value is its own register), with no cap on its temporaries: the number
/// of PISA-T operations. The estimate takes a swap as one operation (the
/// backend emits `SWAP`), and a step of more than one instruction
/// (`Step::Masked`) as the sum of theirs; the module's real count decides
/// (`crate::pass`).
pub fn estimate(s: &Step) -> u32 {
    estimate_with(s, |i| {
        let Instr::Update { op, src, e, .. } = i else {
            return 1;
        };
        let reg = |v: Value| V::Var(v.0 as usize);
        let mut sel = Sel::new(&reg, Mode::Uncompute { cap: u32::MAX });
        sel.update(*op, reg(*src), e);
        sel.finish().map_or(u32::MAX, |ops| ops.len() as u32)
    })
}

pub(crate) fn estimate_with(s: &Step, price: impl Fn(&Instr) -> u32) -> u32 {
    let slots = match s {
        Step::Xor { slot, terms, .. } => terms.iter().map(|(j, _)| *j).chain([*slot]).max(),
        Step::Rot { slot, .. } => Some(*slot),
        Step::Swap(a, b) => Some(*a.max(b)),
        Step::Masked { slot, temp, mask } => {
            let held = match mask {
                Mask::Slot(h) => *h,
                Mask::Lit(_) => 0,
            };
            Some(*slot.max(temp).max(&held))
        }
    };
    let mut cur: Vec<Value> = (0..=slots.unwrap_or(0) as u32).map(Value).collect();
    let mut next = cur.len() as u32;
    let mut fresh = || {
        next += 1;
        Value(next)
    };
    emit::instr(s, &mut cur, &mut fresh)
        .iter()
        .map(price)
        .fold(0, u32::saturating_add)
}

pub(crate) fn update_cap(vars: usize) -> u32 {
    let layout = Layout::registers(vars).or_else(|_| Layout::spilled(vars, 0));
    layout.map_or(0, |l| l.temp_regs())
}

pub(crate) fn update_with_cap(cap: u32, op: UpdateOp, e: &Expr) -> u32 {
    let reg = |v: Value| V::Var(v.0 as usize);
    let target = V::Var(usize::MAX);
    for mode in [Mode::Uncompute { cap }, Mode::Keep] {
        let mut sel = Sel::new(&reg, mode);
        sel.update(op, target, e);
        if let Ok(ops) = sel.finish() {
            return ops.len() as u32;
        }
    }
    u32::MAX
}

/// The backend's selection of the update `d op= e` in a module of `vars`
/// store variables, as the backend selects it (`recant_backend::flow`):
/// temporaries uncomputed after each use, with as many as fit in the
/// registers (those of the registers-only layout, or of the spilled one
/// when the variables do not fit); when more are needed, all kept to the
/// end. The number of PISA-T operations; `u32::MAX` when neither works.
pub fn update(vars: usize, op: UpdateOp, e: &Expr) -> u32 {
    update_with_cap(update_cap(vars), op, e)
}

#[cfg(test)]
mod tests {
    use super::*;
    use recant_backend::compile;
    use recant_mir::lower::lower;

    fn make_mod(p_n: usize, q_k: u32) -> Arc<Module> {
        let pad = "v1 += 1;\n  ".repeat(p_n.saturating_sub(1));
        let src = format!(
            "v0 v1\n\
             procedure p\n  {pad}v1 += 1\n\
             procedure q\n  v1 += {q_k}\n\
             procedure main\n  call p;\n  call q\n"
        );
        Arc::new(lower(&recant_syntax::parse(&src).expect("parse")).expect("lower"))
    }

    #[test]
    fn costed_preserves_none_while_too_far_and_recovers_when_shrunk() {
        let m0 = make_mod(34_000, 1);
        let m_q = make_mod(34_000, 3);
        let m_small = make_mod(10, 1);

        let c0 = costed(&m0).expect("costed m0");
        assert!(matches!(c0.sizes, Some(Count::TooFar(_))));
        assert_eq!(c0.cost.pisa, None);

        let (c_q, _) = c0.changed_checked(&m_q, Place::Proc(1)).expect("changed q");
        assert!(matches!(c_q.sizes, Some(Count::TooFar(_))));
        assert_eq!(c_q.cost.pisa, None);

        let (c_small, chk_small) = c_q
            .changed_checked(&m_small, Place::Proc(0))
            .expect("changed p");
        let want = compile(&chk_small)
            .expect("compile small")
            .program
            .machine
            .prog
            .len();
        assert!(matches!(c_small.sizes, Some(Count::Exact(_))));
        assert_eq!(c_small.cost.pisa, Some(want));
    }
}
