//! Spilled-layout-shift and first-spill-scan incremental recovery paths for
//! [`super::Sizes::recount`] (issue #1965).

use super::pass::{Pass, Piece, charge, charge_len};
use super::recount::{Resolved, fallback_count, finish_recount, main_ends_positions};
use super::shape::{changed, threads};
use super::target::{Fit, FitProbe, Part};
use super::{Count, Sizes};
use crate::far::Far;
use crate::flow::{Graph, ProcCode};
use crate::long;
use crate::regs::spill_cache::TargetModel;
use crate::regs::{Layout, MAX_RESIDENT, SpillModel};
use crate::{Error, Target};
use recant_mir::ir::{Block, Dir, Instr, Link, Module, Proc};
use recant_mir::wf::Checked;
use std::borrow::Cow;
use std::collections::BTreeSet;
use std::sync::Arc;

pub(super) enum SpillProbe {
    None,
    At(usize, usize),
    NeedScan {
        start_target: usize,
        start_block: usize,
    },
}

pub(super) enum ScanOutcome {
    SpillsAt(usize, usize),
    FitsAll,
    OtherError,
}

pub(super) fn probe_full_target(
    code: &Proc,
    graph: &Graph,
    t: Target,
    regs: Layout,
    start_block: usize,
) -> Result<Option<usize>, ()> {
    let none = Far::new();
    let mut pc = ProcCode::counting(code, graph, t, regs, (&none, long::NONE));
    for k in start_block..graph.order().len() {
        match pc.block(k) {
            Err(Error::TooManyTemporaries { .. }) => return Ok(Some(k)),
            Err(_) => return Err(()),
            Ok(e) => charge(&e),
        }
    }
    Ok(None)
}

pub(super) fn target_code<'a>(m: &'a Module, part: &Part) -> Cow<'a, Proc> {
    match part.target {
        Target::Main => Cow::Borrowed(&m.main),
        Target::Proc(i, Dir::Forward) => Cow::Borrowed(&m.procs[i]),
        Target::Proc(_, Dir::Backward) => Cow::Owned(part.proc_view()),
    }
}

pub(super) fn scan_first_spill_parts(
    parts: &[Arc<Part>],
    m: &Module,
    regs: Layout,
    start_target: usize,
    start_block: usize,
) -> ScanOutcome {
    for (i, part) in parts.iter().enumerate().skip(start_target) {
        let sb = if i == start_target { start_block } else { 0 };
        let code = target_code(m, part);
        match probe_full_target(&code, part.graph(), part.target, regs, sb) {
            Ok(Some(k)) => return ScanOutcome::SpillsAt(i, k),
            Err(()) => return ScanOutcome::OtherError,
            Ok(None) => {}
        }
    }
    ScanOutcome::FitsAll
}

fn scan_first_spill_resolved(
    parts: &[Arc<Part>],
    resolved: &Resolved<'_>,
    graphs: &[Arc<Graph>],
    m: &Module,
    regs: Layout,
    start_target: usize,
    start_block: usize,
) -> ScanOutcome {
    for i in start_target..parts.len() {
        let sb = if i == start_target { start_block } else { 0 };
        let code = match &resolved[i] {
            Some((code, _)) => Cow::Borrowed(code.as_ref()),
            None => target_code(m, &parts[i]),
        };
        match probe_full_target(&code, &graphs[i], parts[i].target, regs, sb) {
            Ok(Some(k)) => return ScanOutcome::SpillsAt(i, k),
            Err(()) => return ScanOutcome::OtherError,
            Ok(None) => {}
        }
    }
    ScanOutcome::FitsAll
}

fn affected_by_flipped(
    tm: &TargetModel,
    blocks: &[Arc<Block>],
    graph: &Graph,
    flipped: &[usize],
    stops: bool,
) -> BTreeSet<usize> {
    debug_assert_eq!(tm.blocks.len(), blocks.len());
    let mut out = BTreeSet::new();
    if tm.pw == 0 {
        out.extend(0..graph.order().len());
        return out;
    }
    for (bi, bd) in tm.blocks.iter().enumerate() {
        if bd.touches_any(flipped)
            || (stops && crate::regs::weight::block_has_zero_cost_var(&blocks[bi], flipped))
        {
            let b = &blocks[bi];
            out.insert(graph.pos(bi));
            if matches!(b.head, Link::Fork(_)) {
                out.extend(graph.ends(b.head.labels(), false));
            }
            if matches!(b.tail, Link::Fork(_)) {
                out.extend(graph.ends(b.tail.labels(), true));
            }
            if stops {
                out.extend(threads(blocks, graph, b));
            }
        }
    }
    out
}

type CachedTarget = (Target, Proc, Vec<Arc<Block>>, Arc<Graph>);

fn try_spilled_cached(
    c: &Checked,
    cached: &[CachedTarget],
    spill: &SpillModel,
    first_spill: Option<(usize, usize)>,
    (parks, stops): (bool, bool),
    min_res: usize,
    allow_too_far: bool,
) -> Result<Count, Error> {
    let mem = |l: Layout| Ok(l.with_memory(0, parks)?.with_stops(stops));
    let zero = mem(spill.layout(0, min_res)?)?;
    let none = Far::new();
    let mut counted = Vec::with_capacity(cached.len());
    let mut most = 0u32;
    for (t, code, _, graph) in cached {
        let mut pc = ProcCode::counting(code, graph, *t, zero, (&none, long::NONE));
        let nblocks = pc.order().len();
        let mut pieces = Vec::with_capacity(nblocks);
        let mut slots_t = Vec::with_capacity(nblocks);
        for k in 0..nblocks {
            let e = pc.block(k)?;
            most = most.max(e.slots);
            slots_t.push(e.slots);
            pieces.push(Arc::new(Piece::from_emitted(e)));
        }
        counted.push((pieces, slots_t));
    }
    let l = mem(spill.layout(most, min_res)?)?;
    let mut out = Vec::with_capacity(cached.len());
    for ((t, code, src_blocks, graph), (mut pieces, slots_t)) in cached.iter().zip(counted) {
        if *t == Target::Main && most > 0 && zero.stack_start() == 0 {
            let main_calls = code
                .blocks
                .iter()
                .any(|b| b.body.iter().any(|i| matches!(i, Instr::Call { .. })));
            if main_calls {
                let mut pc = ProcCode::counting(code, graph, *t, l, (&none, long::NONE));
                for k in main_ends_positions(code, graph) {
                    let e = pc.block(k)?;
                    pieces[k] = Arc::new(Piece::from_emitted(e));
                }
            }
        }
        for p in &pieces {
            charge_len(p.len);
        }
        let pass0 = Pass::new(Arc::new(Far::new()), pieces);
        let part = Part::emit_from_pass0(
            code.clone(),
            src_blocks.clone(),
            Arc::clone(graph),
            *t,
            l,
            pass0,
            slots_t,
        )
        .map_err(|(e, _)| e)?;
        out.push(Arc::new(part));
    }
    Sizes::checked_count(l, out, first_spill, Some(spill.clone()), c, allow_too_far)
}

impl Sizes {
    fn probe_first_spill_changed(
        &self,
        m: &Module,
        resolved: &Resolved<'_>,
        same_shape: &[bool],
        graphs: &[Arc<Graph>],
        (parks, stops): (bool, bool),
    ) -> Result<Option<(usize, usize)>, ()> {
        let Some((old_f, old_k)) = self.first_spill else {
            return Ok(None);
        };
        let regs = Layout::registers(m.vars.len())
            .and_then(|l| Ok(l.with_memory(0, parks)?.with_stops(stops)))
            .map_err(|_| ())?;
        let mut probe = SpillProbe::At(old_f, old_k);
        for (i, slot) in resolved.iter().enumerate() {
            let Some((code, _)) = slot else {
                continue;
            };
            let SpillProbe::At(f, k) = probe else {
                break;
            };
            if i > f {
                break;
            }
            if same_shape[i] {
                let again = changed(self.parts[i].blocks(), &code.blocks, &graphs[i], stops)
                    .map_err(|_| ())?;
                let fit = Fit {
                    regs,
                    first: (i == f).then_some(k),
                };
                match fit.probe(code, (self.parts[i].target, &graphs[i]), &again, true) {
                    Ok(FitProbe::Found(pos)) => probe = SpillProbe::At(i, pos),
                    Ok(FitProbe::Unchanged(_)) => {}
                    Ok(FitProbe::OldFits(pos)) => {
                        probe = SpillProbe::NeedScan {
                            start_target: i,
                            start_block: pos + 1,
                        };
                    }
                    Err(_) => return Err(()),
                }
            } else {
                match probe_full_target(code, &graphs[i], self.parts[i].target, regs, 0)? {
                    Some(pos) => probe = SpillProbe::At(i, pos),
                    None if i == f => {
                        probe = SpillProbe::NeedScan {
                            start_target: i + 1,
                            start_block: 0,
                        };
                    }
                    None => {}
                }
            }
        }
        match probe {
            SpillProbe::None => Ok(None),
            SpillProbe::At(f, k) => Ok(Some((f, k))),
            SpillProbe::NeedScan {
                start_target,
                start_block,
            } => match scan_first_spill_resolved(
                &self.parts,
                resolved,
                graphs,
                m,
                regs,
                start_target,
                start_block,
            ) {
                ScanOutcome::SpillsAt(f, k) => Ok(Some((f, k))),
                ScanOutcome::FitsAll | ScanOutcome::OtherError => Err(()),
            },
        }
    }

    pub(super) fn recount_changed_spill(
        &self,
        c: &Checked,
        resolved: &mut Resolved<'_>,
        same_shape: &[bool],
        sm: SpillModel,
        new_zero: Layout,
        (parks, stops, allow_too_far): (bool, bool, bool),
    ) -> Result<Count, Error> {
        let m = c.module();
        let min_res = Layout::min_resident_for(m.vars.len(), 0);
        let graphs: Vec<Arc<Graph>> = (0..self.parts.len())
            .map(|i| match &resolved[i] {
                Some((code, _)) if !same_shape[i] => Arc::new(Graph::of(code, stops)),
                _ => Arc::clone(self.parts[i].graph()),
            })
            .collect();

        let Ok(first_spill) =
            self.probe_first_spill_changed(m, resolved, same_shape, &graphs, (parks, stops))
        else {
            return fallback_count(c, allow_too_far);
        };

        if self.layout.resident_vars() == new_zero.resident_vars()
            && self.layout.stack_start() > 0
            && new_zero.stack_start() > 0
            && sm.targets.len() == self.parts.len()
        {
            let flipped = self.layout.residency_diff(new_zero);
            let mut parts = self.parts.clone();
            let mut ok = true;
            for i in 0..self.parts.len() {
                let tm = &sm.targets[i];
                if let Some((code, src_blocks)) = resolved[i].as_ref() {
                    if same_shape[i] {
                        let Ok(mut redo) =
                            changed(self.parts[i].blocks(), &code.blocks, &graphs[i], stops)
                        else {
                            ok = false;
                            break;
                        };
                        redo.extend(affected_by_flipped(
                            tm,
                            &code.blocks,
                            &graphs[i],
                            &flipped,
                            stops,
                        ));
                        match self.parts[i].reemit_blocks(code, src_blocks.clone(), new_zero, &redo)
                        {
                            Ok(part) => parts[i] = Arc::new(part),
                            Err(_) => {
                                ok = false;
                                break;
                            }
                        }
                    } else {
                        match Part::emit_spilled(
                            code.clone().into_owned(),
                            src_blocks.clone(),
                            Arc::clone(&graphs[i]),
                            self.parts[i].target,
                            new_zero,
                        ) {
                            Ok(part) => parts[i] = Arc::new(part),
                            Err(_) => {
                                ok = false;
                                break;
                            }
                        }
                    }
                } else {
                    let redo = affected_by_flipped(
                        tm,
                        self.parts[i].blocks(),
                        &graphs[i],
                        &flipped,
                        stops,
                    );
                    if !redo.is_empty() {
                        let code = target_code(m, &self.parts[i]);
                        match self.parts[i].reemit_blocks(
                            &code,
                            self.parts[i].src_blocks().to_vec(),
                            new_zero,
                            &redo,
                        ) {
                            Ok(part) => parts[i] = Arc::new(part),
                            Err(_) => {
                                ok = false;
                                break;
                            }
                        }
                    }
                }
            }
            if ok {
                let most = parts
                    .iter()
                    .flat_map(|p| &p.slots)
                    .copied()
                    .max()
                    .unwrap_or(0);
                if let Ok(l) = sm
                    .layout(most, min_res)
                    .and_then(|l| Ok(l.with_memory(0, parks)?.with_stops(stops)))
                {
                    return finish_recount(
                        c,
                        &self.parts,
                        self.long_index.as_ref(),
                        Sizes {
                            layout: l,
                            parts,
                            first_spill,
                            spill: Some(sm),
                            whole: None,
                            long_index: None,
                        },
                        allow_too_far,
                    );
                }
            }
        }

        let cached: Vec<CachedTarget> = self
            .parts
            .iter()
            .enumerate()
            .map(|(i, p)| match resolved[i].take() {
                Some((code, src_blocks)) => (
                    p.target,
                    code.into_owned(),
                    src_blocks,
                    Arc::clone(&graphs[i]),
                ),
                None => (
                    p.target,
                    target_code(m, p).into_owned(),
                    p.src_blocks().to_vec(),
                    Arc::clone(&graphs[i]),
                ),
            })
            .collect();
        match try_spilled_cached(
            c,
            &cached,
            &sm,
            first_spill,
            (parks, stops),
            min_res,
            allow_too_far,
        ) {
            Err(Error::TooManyTemporaries { .. } | Error::TooMuchMemory { .. })
                if min_res < MAX_RESIDENT =>
            {
                try_spilled_cached(
                    c,
                    &cached,
                    &sm,
                    first_spill,
                    (parks, stops),
                    MAX_RESIDENT,
                    allow_too_far,
                )
            }
            res => res,
        }
    }
}
