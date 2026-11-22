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
        let l = self.p.layout;
        let mut st = State {
            regs: vec![T::Const(0); 32],
            mem: BTreeMap::new(),
        };
        let first = l.first_temp();
        for i in 0..l.vars() {
            if let Some(r) = cache.reg_of(i, first) {
                st.regs[r as usize] = T::Atom(i as u32);
            } else {
                match l.home(i) {
                    Home::Reg(r) => st.regs[r.index()] = T::Atom(i as u32),
                    Home::Word(a) => _ = st.mem.insert(a, T::Atom(i as u32)),
                }
            }
        }
        st.regs[30] = T::Atom(SP);
        st.regs[31] = T::Atom(LINK);
        st.regs[l.cond().index()] = cond;
        if cache.at != 0 {
            st.regs[l.addr().index()] = T::Const(cache.at);
        }
        st
    }

    /// Discover the outgoing spill cache from `got` against the expected
    /// variable terms `want_vals`, and build the exact expected machine state.
    pub(super) fn discover_out_cache(
        &self,
        got: &State,
        want_vals: &[T],
        s_at: At,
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
            for p in 0..out_cache.held.len() {
                let r = first + p;
                if r >= addr_reg {
                    break;
                }
                if got.regs[r] == T::Const(0) {
                    continue;
                }
                let found = (0..l.vars()).find(|&i| {
                    matches!(l.home(i), Home::Word(a) if !got.mem.contains_key(&a))
                        && got.regs[r] == want_vals[i]
                        && !out_cache.held.contains(&Some(i))
                });
                if let Some(i) = found {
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
