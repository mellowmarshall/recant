use super::target::Fit;
use super::{Sizes, Whole, target_changed};
use crate::regs::Layout;
use recant_mir::ir::Module;
use std::sync::Arc;

impl Sizes {
    #[doc = "[`Sizes::recount`] without the whole compile: where the counts kept may not be the whole compile's, why ([`Whole`])."]
    pub fn local(&self, m: &Module, proc: Option<usize>) -> Result<Sizes, Whole> {
        let sizes = self.local_parts(m, proc)?;
        match sizes.links_fit() {
            Ok(true) => Ok(sizes),
            _ => Err(Whole::Links),
        }
    }

    fn local_parts(&self, m: &Module, proc: Option<usize>) -> Result<Sizes, Whole> {
        if m.vars.len() != self.layout.vars() {
            return Err(Whole::Vars);
        }
        let may_scratch = self.layout.is_spilled() && crate::scratch::layout(m, 0).is_some();
        if self.layout.is_scratch() || may_scratch {
            return Err(Whole::Spill);
        }
        let parks = crate::parks(m);
        let stops = crate::has_mem_or_flag(m);
        if parks != self.layout.parks() || stops != self.layout.stops() {
            return Err(Whole::Spill);
        }
        let mem = |l: Layout| {
            l.with_memory(0, parks)
                .map(|l| l.with_stops(stops))
                .map_err(|_| Whole::Spill)
        };
        let mut resolved = vec![None; self.parts.len()];
        for (i, p) in self.parts.iter().enumerate() {
            if target_changed(p.target, proc) {
                resolved[i] = p.resolve_code(m);
            }
        }
        let mut next_spill = None;
        if self.layout.is_spilled() {
            let (layout_ok, updated) = if let Some(sm) = self.spill.as_ref()
                && self
                    .parts
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| target_changed(p.target, proc))
                    .all(|(i, p)| {
                        resolved[i]
                            .as_ref()
                            .is_some_and(|(code, _)| p.same_shape_and_calls(code, stops))
                    }) {
                match sm.update(m, proc, self.layout.temp_slots()) {
                    Ok((l, sm)) => (mem(l).ok() == Some(self.layout), Some(sm)),
                    Err(()) => (
                        Layout::spilled_for(m, self.layout.temp_slots())
                            .map_err(|_| Whole::Spill)
                            .and_then(mem)
                            .ok()
                            == Some(self.layout),
                        None,
                    ),
                }
            } else {
                (
                    Layout::spilled_for(m, self.layout.temp_slots())
                        .map_err(|_| Whole::Spill)
                        .and_then(mem)
                        .ok()
                        == Some(self.layout),
                    None,
                )
            };
            if !layout_ok {
                return Err(Whole::Spill);
            }
            next_spill = updated;
        }
        let mut parts = self.parts.clone();
        let mut first_spill = self.first_spill;
        for (i, p) in parts.iter_mut().enumerate() {
            if !target_changed(p.target, proc) {
                continue;
            }
            let fit = match first_spill {
                Some((f, k)) if self.layout.is_spilled() && i <= f => Some(Fit {
                    regs: mem(Layout::registers(m.vars.len()).map_err(|_| Whole::Spill)?)?,
                    first: (i == f).then_some(k),
                }),
                _ => None,
            };
            let (code, src_blocks) = resolved[i].take().ok_or(Whole::Calls)?;
            let (part, first) = p.again(&code, src_blocks, self.layout, fit)?;
            *p = Arc::new(part);
            if let Some(k) = first {
                first_spill = Some((i, k));
            }
        }
        if self.layout.is_spilled()
            && parts
                .iter()
                .flat_map(|p| &p.slots)
                .copied()
                .max()
                .unwrap_or(0)
                != self.layout.temp_slots()
        {
            return Err(Whole::Slots);
        }
        Ok(Sizes {
            layout: self.layout,
            parts,
            first_spill,
            spill: next_spill,
            whole: None,
            long_index: None,
        })
    }
}
