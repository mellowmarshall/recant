//! Opt-in, barrier-local optimization. The MIR park checker settles recursive
//! calls in both directions. The walk below uses those summaries to prove
//! every touched slot live, including inside table procedures. Conflicting
//! entries, unreachable blocks and unknown operands fail closed.
//!
//! Pure updates can only lose reads. Linear synthesis can only address the
//! region's own slots and has no clean-slot contract here. Recheck the
//! emitted instructions too, so a new scratch use must pass the same test.

use crate::pipeline_flags::tracks_charge;
use crate::target_opt::TargetOptError;
use crate::target_score::Strategy;
use crate::{ancilla, cost, emit, pipeline};
use recant_mir::ir::{Block, FlagOp, Instr, Module, Value};
use recant_mir::park::{self, Gives, Need};
use recant_mir::target::TargetArch;
use recant_mir::wf;
use std::collections::HashMap;

/// Counts cover the procedure table and main, once per static instruction.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParkSafeReport {
    /// Nonempty maximal runs of pure instructions.
    pub segments_scanned: usize,
    /// Runs changed by at least one accepted rewrite.
    pub segments_optimized: usize,
    /// Calls, memory operations, flag operations and asserting updates.
    pub barriers_preserved: usize,
    /// Distinct store positions observed parked.
    pub parked_regs_guarded: usize,
    /// Accepted e-graph, linear and fold rewrites.
    pub rewrites_applied: usize,
    /// Static PISA-T size, or R-MIR word count if the backend refused the input.
    pub cost_before: u64,
    /// Same measure as the input.
    pub cost_after: u64,
    /// The input or output failed validation and no edits were returned.
    pub refused: bool,
}

pub(crate) fn barrier(i: &Instr) -> bool {
    match i {
        Instr::Update { e, .. } => e.can_assert(),
        Instr::Swap { .. } => false,
        Instr::Call { .. } | Instr::Flag { .. } | Instr::Mem { .. } => true,
    }
}

const ACTIVE: Need = Need::Is(None);

fn active_segment(code: &[Instr], slots: &HashMap<Value, usize>, flags: &[Need]) -> bool {
    let active = |v: Value| slots.get(&v).and_then(|&s| flags.get(s)) == Some(&ACTIVE);
    code.iter().all(|i| match i {
        Instr::Update { src, dst, e, .. } => {
            let mut live = active(*src) && active(*dst);
            e.each_value(&mut |v| live &= active(v));
            live
        }
        Instr::Swap { src, dst } => [src.0, src.1, dst.0, dst.1].into_iter().all(active),
        _ => false,
    })
}

struct Scan {
    report: ParkSafeReport,
    parked: Vec<bool>,
}

impl Scan {
    fn observe(&mut self, flags: &[Need]) {
        for (seen, f) in self.parked.iter_mut().zip(flags) {
            *seen |= matches!(f, Need::Is(Some(_)));
        }
    }

    fn block(&mut self, b: &Block, mut flags: Vec<Need>, sums: &park::Sums) -> Option<Vec<Need>> {
        self.observe(&flags);
        let slots = ancilla::slots(b);
        let mut start = 0;
        for (at, i) in b.body.iter().enumerate() {
            if !barrier(i) {
                continue;
            }
            if start < at {
                self.report.segments_scanned += 1;
                active_segment(&b.body[start..at], &slots, &flags).then_some(())?;
            }
            self.report.barriers_preserved += 1;
            start = at + 1;
            match i {
                Instr::Flag { op, src, .. } => {
                    let s = slots[src];
                    flags[s] = match op {
                        FlagOp::Park { z } => {
                            self.parked[s] = true;
                            Need::Is(Some(*z))
                        }
                        FlagOp::Wake { .. } => ACTIVE,
                        _ => flags[s],
                    };
                }
                Instr::Call {
                    dir, proc, args, ..
                } => {
                    flags = sums
                        .of(*dir, *proc)
                        .gives
                        .iter()
                        .map(|g| match g {
                            Gives::Is(f) => Need::Is(*f),
                            Gives::Keeps(k) => flags[slots[&args.at(*k)]],
                        })
                        .collect();
                    self.observe(&flags);
                }
                _ => {}
            }
        }
        if start < b.body.len() {
            self.report.segments_scanned += 1;
            active_segment(&b.body[start..], &slots, &flags).then_some(())?;
        }
        Some(b.tail.values().iter().map(|v| flags[slots[&v]]).collect())
    }

    fn checked(c: &wf::Checked, sums: &park::Sums) -> Option<ParkSafeReport> {
        let n = c.module().vars.len();
        let mut scan = Self {
            report: ParkSafeReport::default(),
            parked: vec![false; n],
        };
        for (k, (proc, info)) in c.procs().enumerate() {
            let entry = sums
                .call
                .get(k)
                .map_or_else(|| vec![ACTIVE; n], |s| s.needs.clone());
            let mut incoming = vec![None; proc.blocks.len()];
            let mut todo = vec![(info.begin, entry)];
            while let Some((index, flags)) = todo.pop() {
                if let Some(prior) = &incoming[index] {
                    if prior != &flags {
                        return None;
                    }
                    continue;
                }
                incoming[index] = Some(flags.clone());
                let b = &proc.blocks[index];
                let end = scan.block(b, flags, sums)?;
                for label in b.tail.labels() {
                    todo.push((info.heads[label], end.clone()));
                }
            }
            if incoming.iter().any(Option::is_none) {
                return None;
            }
        }
        scan.report.parked_regs_guarded = scan.parked.iter().filter(|&&p| p).count();
        Some(scan.report)
    }
}

/// Validate both sides of a structural rewrite. Inlining can remove call
/// barriers, so check live slots independently of the barrier indices and
/// require unchanged forward and backward procedure summaries.
pub(crate) fn checked_rewrite(
    m: &Module,
    rewrite: impl FnOnce(&mut Module) -> usize,
) -> (Module, usize) {
    fn validate(m: &Module) -> Result<Option<park::Sums>, ()> {
        let c = wf::check(m).map_err(|_| ())?;
        if !tracks_charge(m) && m.main.borrowed.is_empty() {
            return Ok(None);
        }
        let (sums, _) = park::barriers_main(&c).map_err(|_| ())?;
        Scan::checked(&c, &sums).ok_or(())?;
        Ok(Some(sums))
    }

    if let Ok(before) = validate(m) {
        let mut candidate = m.clone();
        let count = rewrite(&mut candidate);
        if count > 0 && validate(&candidate) == Ok(before) {
            return (candidate, count);
        }
    }
    (m.clone(), 0)
}

/// Eliminate SSA use renaming when comparing barriers. Definitions of a
/// barrier must still be exactly the original definitions.
fn by_slot(b: &Block) -> Block {
    let map = ancilla::slots(b)
        .into_iter()
        .map(|(v, s)| (v, Value(s as u32)))
        .collect();
    let mut out = b.clone();
    emit::rename_rest(&mut out, 0, &map);
    out
}

fn changed_segments(a: &Module, b: &Module) -> Option<usize> {
    fn blocks(m: &Module) -> impl Iterator<Item = &std::sync::Arc<Block>> {
        m.procs.iter().chain([&m.main]).flat_map(|p| &p.blocks)
    }
    let mut changed = 0;
    for (old, new) in blocks(a).zip(blocks(b)) {
        if std::sync::Arc::ptr_eq(old, new) {
            continue;
        }
        let (old, new) = (by_slot(old), by_slot(new));
        if old.head != new.head
            || old.tail != new.tail
            || !old
                .body
                .iter()
                .filter(|i| barrier(i))
                .eq(new.body.iter().filter(|i| barrier(i)))
        {
            return None;
        }
        for (x, y) in old.body.split(barrier).zip(new.body.split(barrier)) {
            if x.is_empty() && !y.is_empty() {
                return None;
            }
            changed += usize::from(x != y);
        }
    }
    Some(changed)
}

pub(crate) fn prices(
    m: &Module,
    out: &Module,
    strategy: Strategy,
) -> Result<(u64, u64), TargetOptError> {
    Ok(if let Some(w) = strategy.weights {
        (w.module(m), w.module(out))
    } else {
        let a = cost::of(m).ok_or(TargetOptError::InvalidInput)?;
        let b = cost::of(out).ok_or(TargetOptError::InvalidOutput)?;
        match a.pisa {
            Some(n) => (
                n as u64,
                b.pisa.ok_or(TargetOptError::InvalidOutput)? as u64,
            ),
            None => (a.rmir as u64, b.rmir as u64),
        }
    })
}

pub(crate) fn run(
    m: &Module,
    strategy: Strategy,
    verify: impl FnOnce(&wf::Checked, &wf::Checked) -> Result<(), TargetOptError>,
) -> Result<(Module, ParkSafeReport), TargetOptError> {
    let checked = wf::check(m).map_err(|_| TargetOptError::InvalidInput)?;
    let flags = park::barriers_main(&checked).map_err(|_| TargetOptError::ParkConflict)?;
    let mut report = Scan::checked(&checked, &flags.0).ok_or(TargetOptError::ParkConflict)?;
    let (out, log) = pipeline::run(m, &[], &mut |_, _| true, strategy);
    let after = wf::check(&out).map_err(|_| TargetOptError::InvalidOutput)?;
    let next = park::barriers_main(&after).map_err(|_| TargetOptError::InvalidOutput)?;
    if log.skipped.is_some()
        || Scan::checked(&after, &next.0).is_none()
        || ((tracks_charge(m) || !m.main.borrowed.is_empty()) && flags != next)
    {
        return Err(TargetOptError::InvalidOutput);
    }
    report.segments_optimized = changed_segments(m, &out).ok_or(TargetOptError::InvalidOutput)?;
    report.rewrites_applied = log.updates.iter().filter(|u| u.accepted).count()
        + log.regions.iter().filter(|r| r.accepted).count()
        + log.folds;
    (report.cost_before, report.cost_after) = prices(m, &out, strategy)?;
    if report.cost_after > report.cost_before {
        return Err(TargetOptError::InvalidOutput);
    }
    verify(&checked, &after)?;
    Ok((out, report))
}

/// Optimize only proven-active segments. On a failed check return the input
/// unchanged, preserving the original stop, including a parked access.
pub fn optimize_park_safe(m: &Module) -> (Module, ParkSafeReport) {
    let model = TargetArch::PisaT.default_model();
    let strategy = Strategy::target(None, model.as_ref());
    run(m, strategy, |_, _| Ok(())).unwrap_or_else(|_| {
        let cost = cost::of(m)
            .and_then(|c| c.pisa)
            .unwrap_or_else(|| cost::rmir(m)) as u64;
        (
            m.clone(),
            ParkSafeReport {
                refused: true,
                cost_before: cost,
                cost_after: cost,
                ..ParkSafeReport::default()
            },
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use recant_mir::ir::{Expr, UpdateOp};

    #[test]
    fn every_read_and_scratch_write_requires_an_active_slot() {
        let slots = HashMap::from([(Value(0), 0), (Value(1), 1), (Value(2), 0)]);
        let code = [Instr::Update {
            src: Value(0),
            dst: Value(2),
            op: UpdateOp::Xor,
            e: Expr::Val(Value(1)),
        }];
        assert!(active_segment(&code, &slots, &[ACTIVE, ACTIVE]));
        for bad in [Need::Any, Need::Is(Some(true)), Need::Is(Some(false))] {
            assert!(!active_segment(&code, &slots, &[ACTIVE, bad]));
            assert!(!active_segment(&code, &slots, &[bad, ACTIVE]));
        }
        assert!(!active_segment(&code, &slots, &[ACTIVE]));
    }
}
