//! The backward stop discipline of the structural check (#433): where the
//! backward run of a statement's code stops from its end, so that the
//! backward form ([`crate::sim_undo`]) needs no words where its guard is
//! false.
//!
//! The check walks the step's instances from the last, each with the term
//! machine at its end (the next instance's start, or the step's end):
//!
//! - **A word instance's backward check.** Its home registers that no
//!   later instance named are fresh. Where there are any, they must all be
//!   named on the instance's backward check line (the last line that names
//!   a register other than r0 and its temporaries, with no branch or
//!   come-from at or past it, [`crate::backend_rules_park::back_line`]):
//!   its backward stop lemma ([`crate::backend_rules::parked_back_lemma`])
//!   says that with one of them parked, the backward run from its end
//!   stops with `TPark` there, the machine as at its end but the
//!   temporaries.
//! - **The memory or flag instance** stops backward as its lemma states
//!   ([`crate::backend_rules_mem`]). Past it (a `burn`'s `BURN w` is a
//!   horizon, so nothing before a burn is reached), a fresh check is
//!   refused (the flags or the memory changed there), and so is any line
//!   that names a `wake`'s register (the undone wake parked it, #427's
//!   review).
//! - **The machine there** must be the step's end on r30 and r31, with
//!   the instance's temporaries 0. The memory or flag instance's must be
//!   the step's end on every home register, every register in `r1..r28`
//!   that is nonzero at the step's end (cached spilled pool registers, #676),
//!   and every home frame word too (its stops' conditions read the end's
//!   words: an address, a `PARKZ` word, and `at_stop` reads cached pool
//!   registers).
//!   A word instance's may differ from the end on the homes a later
//!   instance wrote (#444: `ADD r1, r2; ADD r1, r3`, where a parked b
//!   stops after a changed): the stop keeps those homes with their words
//!   there ([`Back::Park`]'s moved homes, over the step's start as
//!   [`super::Moved`]), as the forward discipline keeps its stops'. Each
//!   later instance is undone by its lemma and R-STEP (every register it
//!   names live), from the machine at its start in the check's term
//!   trace, so the backward run reaches the instance's end with that
//!   machine: the stop's machine is the end's with every register
//!   r1..r29 that differs from it recorded (the moved homes, and since
//!   #449 the pool registers that a statement swapped a frame word into),
//!   with r30 and r31 equal to the end's and the temporaries 0.
//!
//! Where the code does not meet this, it has no backward stops (`None`),
//! and the backward form runs its words where its guard is false.

use super::{Back, Check, Moved, State};
use crate::backend_rules::words;
use crate::backend_rules_park::{back_line, lines};
use crate::backend_terms::T;
use recant_backend::regs::Home;
use recant_backend::rules::{Inst, Meaning, rule};
use recant_emu::isa::Reg;
use recant_mir::ir::FlagOp;
use std::collections::BTreeSet;

impl Check<'_> {
    /// The backward stops of the step just run (module doc), its
    /// instances `trace` and the home registers `homes`.
    pub(super) fn back(
        &self,
        trace: &[(u32, Inst, State)],
        homes: &[u32],
    ) -> Result<Option<Vec<Back>>, String> {
        let Some(ended) = &self.ended else {
            return Ok(None);
        };
        let l = self.p.layout;
        let words_at: Vec<u32> = (0..l.vars())
            .filter_map(|i| match l.home(i) {
                Home::Word(a) => Some(a),
                Home::Reg(_) => None,
            })
            .collect();
        let word = |s: &State, a: u32| s.mem.get(&a).cloned().unwrap_or(T::Const(0));
        let same = |st: &State, temps: &[usize]| {
            homes
                .iter()
                .chain(&[30, 31])
                .all(|r| st.regs[*r as usize] == ended.regs[*r as usize])
                && (1..29u32)
                    .filter(|r| ended.regs[*r as usize] != T::Const(0))
                    .all(|r| st.regs[r as usize] == ended.regs[r as usize])
                && words_at.iter().all(|a| word(st, *a) == word(ended, *a))
                && temps.iter().all(|t| st.regs[*t] == T::Const(0))
        };
        // a word instance's end may differ from the step's end on the
        // homes (a later instance wrote one): r30, r31 and its temporaries
        // as `same`, and the homes that differ, moved (#444); so may a
        // register that is neither (a pool register that holds a frame
        // variable's word the code swapped out, #449), moved too
        let moved = |st: &State, temps: &[usize]| -> Option<Moved> {
            let kept = [30usize, 31].iter().all(|r| st.regs[*r] == ended.regs[*r])
                && temps.iter().all(|t| st.regs[*t] == T::Const(0));
            let regs = (1..30u32)
                .filter(|r| !temps.contains(&(*r as usize)))
                .filter(|r| st.regs[*r as usize] != ended.regs[*r as usize])
                .map(|r| (Home::Reg(Reg::from_bits(r)), st.regs[r as usize].clone()));
            let words = words_at
                .iter()
                .filter(|a| word(st, **a) != word(ended, **a))
                .map(|a| (Home::Word(*a), word(st, *a)));
            kept.then(|| regs.chain(words).collect())
        };
        let msize = l.msize();
        let mut out = Vec::new();
        let mut passed: BTreeSet<u32> = BTreeSet::new();
        // past the memory or flag instance; a wake's register, parked there
        let (mut inst, mut woke) = (false, None);
        for (k, (pc, i, st)) in trace.iter().enumerate().rev() {
            let r =
                rule(&i.rule).ok_or_else(|| format!("rule `{}` is not in the table", i.rule))?;
            let end = trace.get(k + 1).map_or(ended, |x| &x.2);
            let temps: Vec<usize> = (0..r.roles.len())
                .filter(|j| r.is_temp(*j))
                .map(|j| i.regs[j].index())
                .collect();
            let ls = lines(&words(i)?)?;
            let named: BTreeSet<u32> = ls
                .iter()
                .flat_map(|x| x.regs.iter().copied())
                .filter(|x| homes.contains(x))
                .collect();
            if woke.is_some_and(|d| named.contains(&d)) {
                return Ok(None);
            }
            let reg = |j: usize| i.regs.get(j).map_or(0, |x| x.bits());
            let data = matches!(r.meaning, Meaning::Exch)
                && crate::backend_terms::term_max(&st.regs[reg(1) as usize]) < msize;
            if r.meaning.is_memory() || data {
                if !same(end, &temps) {
                    return Ok(None);
                }
                let guard = match r.meaning {
                    Meaning::Guarded(_) => {
                        let check = last_named(r, "SLTUX").ok_or("no SLTUX")?;
                        let stub = *r.stub_lines().last().ok_or("no trap stub")?;
                        Some((check, stub as u32))
                    }
                    Meaning::GuardedPow2(_) => {
                        let stubs = r.stub_lines();
                        if stubs.len() != 1 {
                            return Err("expected one guard trap site".into());
                        }
                        let check = last_named(r, "SRLX").ok_or("no SRLX")?;
                        Some((check, stubs[0] as u32))
                    }
                    _ => None,
                };
                out.push(Back::Inst(guard));
                match r.meaning {
                    Meaning::Flag(FlagOp::Burn | FlagOp::Unburn) => return Ok(Some(out)),
                    Meaning::Flag(FlagOp::Wake { .. }) => woke = Some(reg(0)),
                    _ => {}
                }
                passed.extend(named);
                inst = true;
                continue;
            }
            let fresh: Vec<u32> = named.difference(&passed).copied().collect();
            if fresh.is_empty() {
                continue;
            }
            let ts: Vec<u32> = temps.iter().map(|t| *t as u32).collect();
            let Some(j) = back_line(&ls, &ts) else {
                return Ok(None);
            };
            if inst || !fresh.iter().all(|x| ls[j].regs.contains(x)) {
                return Ok(None);
            }
            let Some(m) = moved(end, &temps) else {
                return Ok(None);
            };
            out.push(Back::Park(pc + j as u32, fresh.clone(), m));
            passed.extend(fresh);
        }
        Ok(Some(out))
    }
}

/// The last line of rule `r`'s code whose mnemonic is `n`.
fn last_named(r: &recant_backend::rules::Rule, n: &str) -> Option<u32> {
    let code: Vec<&str> = r
        .code
        .iter()
        .flat_map(|c| c.lines())
        .map(str::trim)
        .collect();
    code.iter()
        .rposition(|x| x.split_whitespace().next() == Some(n))
        .map(|j| j as u32)
}
