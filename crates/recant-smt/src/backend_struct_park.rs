//! The stop discipline of the structural check (#358): in a module with
//! memory or park flags, where each statement's code may stop, so that the
//! simulation certificates run it as its effect, stops included
//! ([`crate::sim_call::effect`]).
//!
//! Each instance of a word rule rests on its lemma with park flags
//! ([`crate::backend_rules_park`]): with none of the registers it names
//! parked, it runs as its words' lemma says and keeps every flag; with a
//! register named in its straight-line prefix parked, it stops with
//! `TPark` at the first such line, the machine unchanged but its
//! temporaries. A memory or flag instance rests on its own lemma
//! ([`crate::backend_rules_mem`]). The check walks the step's instances in
//! order, with the term machine at each one's start (`Check::run`):
//!
//! - **Operand checks.** A line of an instance's prefix that names a home
//!   register no earlier line named is an operand check: the code stops
//!   there when one of those registers is parked (and none of an earlier
//!   check's). #347's `XORI v, 0` is such a line, as is any instruction of
//!   the step that names `v` first. A home register named only after an
//!   instance's prefix (`rotlv`'s `d`, which a branch may skip) must have
//!   been named by an earlier check, so it is live when reached.
//! - **The machine at a stop.** At the start of every instance that has
//!   an operand check, and of the memory or flag instance, the check keeps
//!   the term machine (its registers r1..r29 and data words that differ
//!   from the step's start): its lemma stops with that machine but its
//!   temporaries, which hold 0 there. So the state at a stop
//!   ([`crate::backend_machine::at_stop`]) is read on the machine the
//!   check found, not assumed unchanged: #347's checks make it the start
//!   in a module that parks, and where an operand is named after a write
//!   (a module that never parks: a parked operand there needs a free flag
//!   at a block start that an earlier statement did not trap on) the
//!   claim compares the state it really has. No flag and no memory word
//!   has changed yet: the memory or flag instance is the step's only one,
//!   and no operand check comes after it, nor any line naming a register
//!   whose flag it changed.
//! - **Exactly the statement's.** The home registers the code names are
//!   exactly those of the variables the statement reads or writes (as
//!   R-MIR checks them: `rmir_block::touched`, a condition's reads): one
//!   it misses would let PISA-T run where the core stops; one too many
//!   would stop where the core runs.

use super::{Cache, Check, MemInst, Moved, State, Stops};
use crate::backend_rules::words;
use crate::backend_rules_park::{lines, prefix};
use crate::backend_terms::T;
use recant_backend::regs::Home;
use recant_backend::rules::{Meaning, rule};
use recant_mir::ir::FlagOp;
use std::collections::BTreeSet;

impl Check<'_> {
    /// The stops of the step just run (module doc), whose statement reads
    /// or writes the variables at the positions `touched`; empty in a
    /// module of words alone.
    pub(super) fn stops(
        &mut self,
        touched: &[usize],
        in_cache: Cache,
        zero_in: &[usize],
    ) -> Result<Stops, String> {
        if !self.memory {
            return Ok(Stops::default());
        }
        let l = self.p.layout;
        let homes: Vec<u32> = (0..l.vars())
            .filter_map(|i| match l.home(i) {
                Home::Reg(r) => Some(r.bits()),
                Home::Word(_) => None,
            })
            .collect();
        let start = self.start_cached_zero(T::Const(0), &in_cache, zero_in);
        let msize = l.msize();
        let mut out = Stops::default();
        let mut passed: BTreeSet<u32> = BTreeSet::new();
        let mut flagged: Option<u32> = None;
        let trace = std::mem::take(&mut self.trace);
        for (pc, i, st) in trace.iter().cloned() {
            let r =
                rule(&i.rule).ok_or_else(|| format!("rule `{}` is not in the table", i.rule))?;
            let ls = lines(&words(&i)?)?;
            let named: BTreeSet<u32> = ls
                .iter()
                .flat_map(|x| x.regs.iter().copied())
                .filter(|x| homes.contains(x))
                .collect();
            if flagged.is_some_and(|f| named.contains(&f)) {
                return Err(format!(
                    "{}: names a register whose flag the step changed",
                    i.rule
                ));
            }
            let reg = |k: usize| i.regs.get(k).map_or(0, |x| x.bits());
            let data = matches!(r.meaning, Meaning::Exch)
                && crate::backend_terms::term_max(&st.regs[reg(1) as usize]) < msize;
            if r.meaning.is_memory() || data {
                let at = |n: &str| ls_named(r, n);
                let guard = match r.meaning {
                    Meaning::Guarded(_) => {
                        let stub = *r.stub_lines().first().ok_or("no trap stub")?;
                        let access = at("acc").ok_or("no access")?;
                        Some((at("SLTUX").ok_or("no SLTUX")?, stub as u32, access))
                    }
                    Meaning::GuardedPow2(_) => {
                        let stubs = r.stub_lines();
                        if stubs.len() != 1 {
                            return Err("expected one guard trap site".into());
                        }
                        let stub = stubs[0] as u32;
                        Some((at("SRLX").ok_or("no SRLX")?, stub, stub))
                    }
                    _ => None,
                };
                if let Meaning::Flag(FlagOp::Park { .. } | FlagOp::Wake { .. }) = r.meaning {
                    flagged = Some(reg(0));
                }
                out.inst = Some(MemInst {
                    at: pc,
                    d: reg(0),
                    a: reg(1),
                    guard,
                    moved: moved(&st, &start),
                });
                passed.extend(named);
                continue;
            }
            let mut here = Vec::new();
            for (j, x) in ls.iter().take(prefix(&ls)).enumerate() {
                let fresh: BTreeSet<u32> = x
                    .regs
                    .iter()
                    .copied()
                    .filter(|x| homes.contains(x) && !passed.contains(x))
                    .collect();
                if !fresh.is_empty() {
                    passed.extend(&fresh);
                    let m = moved(&st, &start);
                    here.push((pc + j as u32, fresh.into_iter().collect(), m));
                }
            }
            if let Some(x) = named.iter().find(|x| !passed.contains(x)) {
                return Err(format!(
                    "{}: names r{x} only past a branch, with no operand check before",
                    i.rule
                ));
            }
            if !here.is_empty() {
                if out.inst.is_some() {
                    return Err(format!(
                        "{}: an operand check after the memory or flag instance",
                        i.rule
                    ));
                }
                out.park.extend(here);
            }
        }
        let want: BTreeSet<u32> = touched
            .iter()
            .filter_map(|k| match l.home(*k) {
                Home::Reg(r) => Some(r.bits()),
                Home::Word(_) => None,
            })
            .collect();
        if passed != want {
            return Err(format!(
                "the code names the home registers {passed:?}, the statement's are {want:?}"
            ));
        }
        out.named = passed.into_iter().collect();
        out.back = self.back(&trace, &homes)?;
        Ok(out)
    }
}

/// The registers r1..r29 and data words of `st` that differ from
/// `start`, with their words.
fn moved(st: &State, start: &State) -> Moved {
    let mut out: Moved = (1..30u32)
        .filter(|r| st.regs[*r as usize] != start.regs[*r as usize])
        .map(|r| {
            (
                Home::Reg(recant_emu::isa::Reg::from_bits(r)),
                st.regs[r as usize].clone(),
            )
        })
        .collect();
    let word = |s: &State, a: u32| s.mem.get(&a).cloned().unwrap_or(T::Const(0));
    let addrs: BTreeSet<u32> = st.mem.keys().chain(start.mem.keys()).copied().collect();
    out.extend(
        addrs
            .into_iter()
            .filter(|a| word(st, *a) != word(start, *a))
            .map(|a| (Home::Word(a), word(st, a))),
    );
    out
}

/// The first line of rule `r`'s code whose mnemonic is `n` (`acc`: its
/// `EXCH {d}, [{a}]` or `MXOR {d}, [{a}]`).
fn ls_named(r: &recant_backend::rules::Rule, n: &str) -> Option<u32> {
    let mut code = r.code.iter().flat_map(|c| c.lines()).map(str::trim);
    code.position(|x| match n {
        "acc" => x == "EXCH {d}, [{a}]" || x == "MXOR {d}, [{a}]",
        _ => x.split_whitespace().next() == Some(n),
    })
    .map(|j| j as u32)
}
