//! Spill-cache state construction and outgoing-cache discovery for the
//! structural backend check ([`super`], #632).

use super::{Cache, Check, LINK, SP, State};
use crate::backend_terms::T;
use recant_backend::At;
use recant_backend::regs::Home;
use std::collections::BTreeMap;

impl<'a> Check<'a> {
    /// The machine at a step's start: variable i's own word in its home.
    pub(super) fn start(&self, cond: T) -> State {
        self.start_cached(cond, &Cache::default())
    }

    /// The machine at a step's start under spill cache `cache`: each cached
    /// variable sits in its pool register with its frame word 0, and `r29`
    /// holds `cache.at`.
    pub(super) fn start_cached(&self, cond: T, cache: &Cache) -> State {
        self.start_cached_zero(cond, cache, &[])
    }

    /// Discover the outgoing spill cache from `got` against the expected
    /// variable terms `want_vals`, and build the exact expected machine
    /// state. Each nonzero pool register `r` is matched to a frame
    /// variable whose word is absent and whose expected term `r` holds,
    /// by provenance first (#782; with entry zeros two variables may hold
    /// one term): (a) the variable `in_cache` held there, where no frame
    /// `EXCH` of this step moved `r`; (b) the variable whose frame word
    /// the step's last frame `EXCH` on `r` loaded; (c) any other one.
    pub(super) fn discover_out_cache(
        &self,
        got: &State,
        want_vals: &[T],
        (s_at, in_cache): (At, &Cache),
    ) -> Result<(Cache, State), String> {
        let l = self.p.layout;
        let mut out_cache = Cache::default();
        if l.is_spilled() {
            let addr_reg = l.addr().index();
            out_cache.at = match got.regs[addr_reg] {
                T::Const(a) if a == 0 || (a > l.msize() && a <= l.msize() + l.frame()) => a,
                ref other => {
                    return Err(format!(
                        "{s_at:?}: address register r29 holds {other:?} at step end"
                    ));
                }
            };
            let first = l.first_temp() as usize;
            let regs: Vec<(usize, usize)> = (0..out_cache.held.len())
                .map(|p| (p, first + p))
                .filter(|(_, r)| *r < addr_reg && got.regs[*r] != T::Const(0))
                .collect();
            let fits = |i: usize, r: usize, held: &[Option<usize>]| {
                matches!(l.home(i), Home::Word(a) if !got.mem.contains_key(&a))
                    && got.regs[r] == want_vals[i]
                    && !held.contains(&Some(i))
            };
            // provenance first: (a), then (b)
            for &(p, r) in &regs {
                let last = self.frame_loads.iter().rev().find(|(d, _)| *d == r);
                let kept = in_cache.held[p].filter(|_| last.is_none());
                let loaded =
                    last.and_then(|(_, a)| (0..l.vars()).find(|&i| l.home(i) == Home::Word(*a)));
                let found = kept
                    .filter(|i| fits(*i, r, &out_cache.held))
                    .or(loaded.filter(|i| fits(*i, r, &out_cache.held)));
                if let Some(i) = found {
                    out_cache.held[p] = Some(i);
                }
            }
            // then (c), for the registers left
            for &(p, r) in &regs {
                if out_cache.held[p].is_none()
                    && let Some(i) = (0..l.vars()).find(|&i| fits(i, r, &out_cache.held))
                {
                    out_cache.held[p] = Some(i);
                }
            }
        }
        let mut want = State {
            regs: vec![T::Const(0); 32],
            mem: BTreeMap::new(),
        };
        let first = l.first_temp();
        for (i, val) in want_vals.iter().enumerate() {
            if *val == T::Const(0) {
                continue;
            }
            if let Some(r) = out_cache.reg_of(i, first) {
                want.regs[r as usize] = val.clone();
            } else {
                match l.home(i) {
                    Home::Reg(r) => want.regs[r.index()] = val.clone(),
                    Home::Word(a) => _ = want.mem.insert(a, val.clone()),
                }
            }
        }
        want.regs[30] = T::Atom(SP);
        want.regs[31] = T::Atom(LINK);
        if out_cache.at != 0 {
            want.regs[l.addr().index()] = T::Const(out_cache.at);
        }
        Ok((out_cache, want))
    }
}
