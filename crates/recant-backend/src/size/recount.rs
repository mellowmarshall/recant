//! Incremental [`Sizes::recount`] recovery paths across `Whole::Slots`,
//! `Whole::Spill`, and single-procedure `Whole::Shape` / same-target-set
//! `Whole::Calls` (issue #1965).

use super::long::{self, LongCount};
use super::long_index::LongIndex;
use super::pass::charge_len;
use super::recount_spill::{ScanOutcome, SpillProbe, probe_full_target, scan_first_spill_parts};
use super::target::{Fit, FitProbe, Part};
use super::{Count, Sizes, target_changed};
use crate::flow::Graph;
use crate::regs::{Layout, MAX_RESIDENT, SpillModel};
use crate::{Error, Target, callees};
use recant_mir::ir::{Block, Link, Module, Proc};
use recant_mir::wf::Checked;
use std::borrow::Cow;
use std::collections::BTreeSet;
use std::sync::Arc;

pub(super) type Resolved<'a> = Vec<Option<(Cow<'a, Proc>, Vec<Arc<Block>>)>>;

fn same_targets_order(m: &Module, parts: &[Arc<Part>], resolved: &Resolved<'_>) -> bool {
    let mut found = vec![Target::Main];
    let mut out_len = 0usize;
    let mut k = 0;
    while let Some(&t) = found.get(k) {
        k += 1;
        if let Target::Proc(i, _) = t
            && i >= m.procs.len()
        {
            continue;
        }
        if parts.get(out_len).map(|p| p.target) != Some(t) {
            return false;
        }
        if let Some((code, _)) = &resolved[out_len] {
            for c in callees(code) {
                if !found.contains(&c) {
                    found.push(c);
                }
            }
        } else {
            for &c in parts[out_len].calls() {
                if !found.contains(&c) {
                    found.push(c);
                }
            }
        }
        out_len += 1;
    }
    out_len == parts.len()
}

pub(super) fn main_ends_positions(code: &Proc, graph: &Graph) -> BTreeSet<usize> {
    let mut out = BTreeSet::new();
    for (k, &bi) in graph.order().iter().enumerate() {
        let b = &code.blocks[bi];
        if matches!(b.head, Link::Ends(_)) || matches!(b.tail, Link::Ends(_)) {
            out.insert(k);
        }
    }
    out
}

pub(super) fn fallback_count(c: &Checked, allow_too_far: bool) -> Result<Count, Error> {
    if allow_too_far {
        Sizes::count_of(c)
    } else {
        Sizes::of(c).map(Count::Exact)
    }
}

pub(super) fn finish_recount(
    c: &Checked,
    prev_parts: &[Arc<Part>],
    prev_long: Option<&Arc<LongIndex>>,
    sizes: Sizes,
    allow_too_far: bool,
) -> Result<Count, Error> {
    match sizes.links_fit() {
        Ok(true) => Ok(Count::Exact(sizes)),
        _ => {
            let no_reg_probe =
                !sizes.layout.is_spilled() || Layout::registers(c.module().vars.len()).is_err();
            if no_reg_probe {
                let (res, long_index) = match prev_long {
                    Some(idx) => {
                        long::count_incremental(sizes.layout, prev_parts, &sizes.parts, idx)
                    }
                    None => long::count_with_index(sizes.layout, &sizes.parts),
                };
                match res {
                    LongCount::Exact(len) => {
                        sizes.charge_passes();
                        charge_len(len);
                        return Ok(Count::Exact(Sizes {
                            whole: Some(len as usize),
                            long_index,
                            ..sizes
                        }));
                    }
                    LongCount::TooFar if allow_too_far => {
                        sizes.charge_passes();
                        return Ok(Count::TooFar(Sizes {
                            whole: None,
                            long_index,
                            ..sizes
                        }));
                    }
                    LongCount::TooFar | LongCount::Fallback => {}
                }
            }
            fallback_count(c, allow_too_far)
        }
    }
}

impl Sizes {
    pub(super) fn recount_incremental(
        &self,
        c: &Checked,
        proc: Option<usize>,
        was_too_far: bool,
        allow_too_far: bool,
    ) -> Result<Count, Error> {
        let m = c.module();
        let n = m.vars.len();
        if n != self.layout.vars() {
            return fallback_count(c, allow_too_far);
        }
        let may_scratch = self.layout.is_spilled() && crate::scratch::layout(m, 0).is_some();
        if self.layout.is_scratch() || may_scratch {
            return fallback_count(c, allow_too_far);
        }
        let parks = crate::parks(m);
        let stops = crate::has_mem_or_flag(m);
        if parks != self.layout.parks() || stops != self.layout.stops() {
            return fallback_count(c, allow_too_far);
        }

        let mut resolved: Resolved<'_> = vec![None; self.parts.len()];
        let mut any_changed = false;
        let mut same_shape = vec![true; self.parts.len()];
        let mut all_same_shape = true;
        for (i, p) in self.parts.iter().enumerate() {
            if !target_changed(p.target, proc) {
                continue;
            }
            any_changed = true;
            let Some(res) = p.resolve_code(m) else {
                return fallback_count(c, allow_too_far);
            };
            let same = p.same_shape_and_calls(&res.0, stops);
            same_shape[i] = same;
            all_same_shape &= same;
            resolved[i] = Some(res);
        }
        if !any_changed {
            return Ok(if was_too_far {
                Count::TooFar(self.clone())
            } else {
                Count::Exact(self.clone())
            });
        }
        if !all_same_shape && !same_targets_order(m, &self.parts, &resolved) {
            return fallback_count(c, allow_too_far);
        }

        if !self.layout.is_spilled() {
            return self.recount_registers(c, &mut resolved, &same_shape, allow_too_far);
        }

        let mem =
            |l: Layout| -> Result<Layout, Error> { Ok(l.with_memory(0, parks)?.with_stops(stops)) };
        let min_res = Layout::min_resident_for(n, 0);
        let (next_spill, new_zero) = if n > MAX_RESIDENT {
            let sm = match &self.spill {
                Some(sm) => {
                    let upd = if all_same_shape {
                        sm.update_same_shape_resolved(m, proc, &resolved)
                    } else {
                        sm.update_shape_resolved(m, proc, &resolved)
                    };
                    match upd {
                        Ok(s) => s,
                        Err(()) => match SpillModel::of(m) {
                            Some(s) => s,
                            None => return fallback_count(c, allow_too_far),
                        },
                    }
                }
                None => match SpillModel::of(m) {
                    Some(s) => s,
                    None => return fallback_count(c, allow_too_far),
                },
            };
            let Ok(zero) = sm.layout(0, min_res).and_then(mem) else {
                return fallback_count(c, allow_too_far);
            };
            (Some(sm), zero)
        } else {
            let Ok(zero) = Layout::spilled(n, 0).and_then(mem) else {
                return fallback_count(c, allow_too_far);
            };
            (None, zero)
        };

        if new_zero == self.layout.without_slots() {
            self.recount_same_spill(
                c,
                &mut resolved,
                &same_shape,
                next_spill,
                (parks, stops),
                allow_too_far,
            )
        } else {
            let Some(sm) = next_spill else {
                return fallback_count(c, allow_too_far);
            };
            self.recount_changed_spill(
                c,
                &mut resolved,
                &same_shape,
                sm,
                new_zero,
                (parks, stops, allow_too_far),
            )
        }
    }

    fn recount_registers(
        &self,
        c: &Checked,
        resolved: &mut Resolved<'_>,
        same_shape: &[bool],
        allow_too_far: bool,
    ) -> Result<Count, Error> {
        let mut parts = self.parts.clone();
        for (i, slot) in resolved.iter_mut().enumerate() {
            let Some((code, src_blocks)) = slot.take() else {
                continue;
            };
            let part = if same_shape[i] {
                match self.parts[i].again(&code, src_blocks, self.layout, None) {
                    Ok((part, _)) => part,
                    Err(_) => return fallback_count(c, allow_too_far),
                }
            } else {
                match Part::emit(
                    code.into_owned(),
                    src_blocks,
                    self.parts[i].target,
                    self.layout,
                    Vec::new(),
                ) {
                    Ok(part) => part,
                    Err(_) => return fallback_count(c, allow_too_far),
                }
            };
            parts[i] = Arc::new(part);
        }
        finish_recount(
            c,
            &self.parts,
            self.long_index.as_ref(),
            Sizes {
                layout: self.layout,
                parts,
                first_spill: None,
                spill: None,
                whole: None,
                long_index: None,
            },
            allow_too_far,
        )
    }

    fn recount_same_spill(
        &self,
        c: &Checked,
        resolved: &mut Resolved<'_>,
        same_shape: &[bool],
        next_spill: Option<SpillModel>,
        (parks, stops): (bool, bool),
        allow_too_far: bool,
    ) -> Result<Count, Error> {
        let m = c.module();
        let regs = match self.first_spill {
            Some(_) => match Layout::registers(m.vars.len())
                .and_then(|l| Ok(l.with_memory(0, parks)?.with_stops(stops)))
            {
                Ok(r) => Some(r),
                Err(_) => return fallback_count(c, allow_too_far),
            },
            None => None,
        };
        let mut probe = match self.first_spill {
            Some((f, k)) => SpillProbe::At(f, k),
            None => SpillProbe::None,
        };
        let mut parts = self.parts.clone();
        for (i, slot) in resolved.iter_mut().enumerate() {
            let Some((code, src_blocks)) = slot.take() else {
                continue;
            };
            if same_shape[i] {
                let fit = match probe {
                    SpillProbe::At(f, k) if i <= f => Some(Fit {
                        regs: regs.unwrap(),
                        first: (i == f).then_some(k),
                    }),
                    _ => None,
                };
                let (part, fp) =
                    match self.parts[i].again_recount(&code, src_blocks, self.layout, fit) {
                        Ok(res) => res,
                        Err(_) => return fallback_count(c, allow_too_far),
                    };
                parts[i] = Arc::new(part);
                if matches!(probe, SpillProbe::At(f, _) if i <= f) {
                    match fp {
                        FitProbe::Found(pos) => probe = SpillProbe::At(i, pos),
                        FitProbe::Unchanged(_) => {}
                        FitProbe::OldFits(pos) => {
                            probe = SpillProbe::NeedScan {
                                start_target: i,
                                start_block: pos + 1,
                            };
                        }
                    }
                }
            } else {
                let graph = Arc::new(Graph::of(&code, stops));
                if let SpillProbe::At(f, _) = probe
                    && i <= f
                {
                    match probe_full_target(&code, &graph, self.parts[i].target, regs.unwrap(), 0) {
                        Ok(Some(pos)) => probe = SpillProbe::At(i, pos),
                        Ok(None) if i == f => {
                            probe = SpillProbe::NeedScan {
                                start_target: i + 1,
                                start_block: 0,
                            };
                        }
                        Ok(None) => {}
                        Err(()) => return fallback_count(c, allow_too_far),
                    }
                }
                let part = match Part::emit_spilled(
                    code.into_owned(),
                    src_blocks,
                    graph,
                    self.parts[i].target,
                    self.layout,
                ) {
                    Ok(part) => part,
                    Err(_) => return fallback_count(c, allow_too_far),
                };
                parts[i] = Arc::new(part);
            }
        }
        let first_spill = match probe {
            SpillProbe::None => None,
            SpillProbe::At(f, k) => Some((f, k)),
            SpillProbe::NeedScan {
                start_target,
                start_block,
            } => {
                match scan_first_spill_parts(&parts, m, regs.unwrap(), start_target, start_block) {
                    ScanOutcome::SpillsAt(f, k) => Some((f, k)),
                    ScanOutcome::FitsAll | ScanOutcome::OtherError => {
                        return fallback_count(c, allow_too_far);
                    }
                }
            }
        };
        let new_most = parts
            .iter()
            .flat_map(|p| &p.slots)
            .copied()
            .max()
            .unwrap_or(0);
        let new_layout = if new_most == self.layout.temp_slots() {
            self.layout
        } else {
            let Ok(l) = self.layout.with_slots(new_most) else {
                return fallback_count(c, allow_too_far);
            };
            if (self.layout.stack_start() == 0) != (l.stack_start() == 0)
                && parts
                    .first()
                    .is_some_and(|p| p.target == Target::Main && !p.calls().is_empty())
            {
                let redo = main_ends_positions(&m.main, parts[0].graph());
                match parts[0].reemit_blocks(&m.main, Vec::new(), l, &redo) {
                    Ok(main_part) => parts[0] = Arc::new(main_part),
                    Err(_) => return fallback_count(c, allow_too_far),
                }
            }
            l
        };
        finish_recount(
            c,
            &self.parts,
            self.long_index.as_ref(),
            Sizes {
                layout: new_layout,
                parts,
                first_spill,
                spill: next_spill,
                whole: None,
                long_index: None,
            },
            allow_too_far,
        )
    }
}
