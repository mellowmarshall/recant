//! The backward stops of the branch pairs' path ends (#444): where a path
//! end's cases do not cover every machine, the backward run from it in the
//! case no path ends there with stops at the pair's branch, by a lemma
//! proved on the encoding's backward steps (R-STEP covers runs, not
//! stops).
//!
//! **Which ends.** A path that lands (BR 0) and starts at a `BNZ` on a
//! branch condition register `c` (`Layout::cond`, or a resident variable
//! register, #692, #784; `cond-jump`, `far-jump`,
//! `far-jump-or`): its two paths from that `BNZ` land at two places, and
//! each landing is the end of one path only, so its case (`c` 0, or not 0)
//! covers half the machines. A pair that starts at a `BRA` (`cond-entry`,
//! `far-entry`) has both cases at its landing, and the backward form takes
//! it from every machine ([`crate::sim_jumps::covers`]).
//!
//! **The stop.** Backward, a branch and its come-from swap roles: the
//! `BNZ` checks BR as a come-from does (`pisa_step`'s `come_from`).
//! From the path's end, BR 0, with `c` in the other case, the backward
//! run undoes the path's words to its `BNZ` (they read only BR and the
//! PC) and stops there with `TCome`: BR is the `BNZ`'s offset where the
//! path took the branch (`c` not 0), and the run arrives with it while
//! the come-from check of `c` 0 needs BR 0; BR is 0 where the path fell
//! through (`c` 0), and `c` not 0 needs the offset. Every register, flag
//! and data word is as at the end. The lemma states this per path, from
//! any machine at its end with `c` in the other case (with park flags:
//! `c`'s flag live, every other flag free), and Z3 proves it on the
//! template's words at their real indices, as the flow lemma
//! ([`crate::backend_rules::flow_lemma`]).
//!
//! The stop is `SAssert`'s: a `TCome` on a `BNZ` on a branch condition
//! register (`Layout::is_cond_reg`), backward ([`crate::backend_machine::Traps::matches`]). The backward
//! form ([`crate::sim_undo`]) adds it as the outcome of the case no path
//! ends with, so the end runs no word.

use crate::backend_flow::Placed;
use crate::cert::{Certificate, Claim, two_checks};
use crate::pisa::{self, Image, Mach, Why};
use crate::pisa_merge::merged;
use crate::pisa_word::{Val, Words, sext16};
use crate::smtlib::{Script, Sort, and, app, eq, not};
use recant_backend::rules::flows::{Flow, To, When, flow};
use recant_emu::isa::Reg;
use recant_mir::ir::Dir;
use std::collections::BTreeMap;

/// The backward stop of a path that lands (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BackStop {
    /// The condition register.
    pub c: Reg,
    /// The path's case: the stop is in the other one.
    pub when: When,
    /// The path's start, its `BNZ`: where the backward run stops.
    pub start: u32,
    /// The path's end (BR 0 there).
    pub end: u32,
    /// BR at the stop.
    pub br: u32,
}

/// The backward stops of the paths of `pl` under template `f` (module
/// doc): each path that lands, with a case, from a `BNZ` on `c`.
pub fn back_stops(f: &Flow, pl: &Placed) -> Result<Vec<BackStop>, String> {
    // a threaded pair states its own (`crate::backend_flow_pair`)
    let Some(k) = f.roles.iter().position(|r| *r == "c") else {
        return Ok(Vec::new());
    };
    if crate::backend_flow_pair::is_pair(f) {
        return Ok(Vec::new());
    }
    let c = pl.inst.regs[k];
    let words: BTreeMap<u32, u32> = crate::backend_place::words_in(f, pl, &|_| None)?
        .into_iter()
        .collect();
    let mut out = Vec::new();
    for p in f.paths {
        let (To::Land(..), false) = (p.to, p.when == When::Any) else {
            continue;
        };
        let start = pl.at[p.from.0] + p.from.1 as u32;
        let Some(d) = words
            .get(&start)
            .and_then(|w| crate::pisa_decode::decode(*w).ok())
        else {
            continue;
        };
        if d.name != "IBnz" || d.field("s") != Ok(c.bits()) {
            continue;
        }
        let br = match p.when {
            When::NonZero => sext16(d.field("off")?),
            _ => 0,
        };
        let end = crate::backend_place::reach(pl, p.to).pc;
        out.push(BackStop {
            c,
            when: p.when,
            start,
            end,
            br,
        });
    }
    Ok(out)
}

/// The backward stops of every placed pair of `placed`, by end.
pub(crate) fn by_end(
    placed: &std::collections::BTreeSet<Placed>,
) -> Result<BTreeMap<u32, Vec<BackStop>>, String> {
    let mut out: BTreeMap<u32, Vec<BackStop>> = BTreeMap::new();
    for pl in placed {
        let Some(f) = flow(&pl.inst.flow) else {
            continue;
        };
        for b in back_stops(f, pl)? {
            out.entry(b.end).or_default().push(b);
        }
    }
    Ok(out)
}

/// The backward stop lemma of the placed pair `pl` (module doc), `None`
/// for a pair with no such path; `parked`: with a free flag on every
/// register, `c`'s live (a program with memory or park flags).
pub fn lemma(pl: &Placed, parked: bool) -> Result<Option<Certificate>, String> {
    let f =
        flow(&pl.inst.flow).ok_or_else(|| format!("{}: not a flow of the table", pl.inst.flow))?;
    let stops = back_stops(f, pl)?;
    lemma_with(f, pl, &stops, (parked, parked))
}

/// [`lemma`] with the code of template `f` and the stops `stops` (the
/// table's, or wrong ones: a near miss); `(parked, live)`: with `live`
/// false, a parked lemma leaves out that `c` is live (a near miss too).
pub fn lemma_with(
    f: &Flow,
    pl: &Placed,
    stops: &[BackStop],
    (parked, live): (bool, bool),
) -> Result<Option<Certificate>, String> {
    if stops.is_empty() {
        return Ok(None);
    }
    let i = &pl.inst;
    let name = match parked {
        false => format!("flow {} {:?} at {:?} back", i.flow, i.regs, pl.at),
        true => format!("flow {} {:?} at {:?} parked back", i.flow, i.regs, pl.at),
    };
    let words = crate::backend_place::words_in(f, pl, &|_| None)?;
    let top = words
        .iter()
        .map(|(a, _)| *a)
        .chain(stops.iter().map(|b| b.end));
    let top = top.max().ok_or_else(|| format!("{name}: no code"))?;
    let mut prog = vec![0; top as usize + 1];
    for (a, w) in &words {
        prog[*a as usize] = *w;
    }
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt backend flow back lemma: {name}\nclaim: from any machine at a path's end with BR 0 and the condition register in the other case, the backward run stops with TCome at the path's BNZ with the stated BR, every register{} and data word unchanged\nthe first check-sat must be sat, the second unsat",
        match parked {
            false => "",
            true => ", flag (from a free flag on every register, the condition register's live)",
        }
    ));
    let mut inputs = Vec::new();
    let mut start: Vec<Val> = vec![Val::C(0)];
    for n in 1..32u32 {
        let x = s.declare(&format!("r{n}"), Sort::Bv(32));
        inputs.push(x.clone());
        start.push(Val::T(x));
    }
    let mut mem = BTreeMap::new();
    for a in 0..2u32 {
        let x = s.declare(&format!("word{a}"), Sort::Bv(32));
        inputs.push(x.clone());
        mem.insert(a, x);
    }
    let park = match parked {
        false => crate::pisa_state::live(),
        true => crate::backend_rules_park::flags(&mut s, &[], &mut inputs),
    };
    let zero = Val::C(0).term();
    let mut claim = Vec::new();
    let mut w = Words::new(&mut s);
    for b in stops {
        let c = b.c.index();
        // the other case
        let mut guard = vec![match b.when {
            When::Zero => not(&eq(&start[c].term(), &zero)),
            _ => eq(&start[c].term(), &zero),
        }];
        if parked && live {
            guard.push(eq(&park[c], &crate::machine::live()));
        }
        let guard = and(&guard);
        let mut m = Mach::new(b.end, start.clone());
        m.park.clone_from(&park);
        for (a, x) in &mem {
            m.mem.insert(*a, Val::T(x.clone()));
        }
        let img = Image {
            prog: &prog,
            mem: mem.len(),
            free: &[],
        };
        let ends = pisa::run(&mut w, img, Dir::Backward, vec![(guard.clone(), m)])
            .map_err(|e| e.to_string())?;
        let done: Vec<_> = ends
            .iter()
            .filter(|t| t.why == Why::TCome && t.m.next(Dir::Backward) == b.start && t.m.br == b.br)
            .collect();
        let fin = merged(&mut w, &done);
        let mut all = vec![fin.any.clone()];
        all.extend((1..32).map(|n| eq(&fin.regs[n], &start[n].term())));
        if parked {
            all.extend((0..32).map(|n| eq(&fin.park[n], &park[n])));
        }
        let addrs: std::collections::BTreeSet<u32> =
            mem.keys().chain(fin.mem.keys()).copied().collect();
        for a in addrs {
            let got = fin.mem.get(&a).unwrap_or(&zero);
            all.push(eq(got, mem.get(&a).unwrap_or(&zero)));
        }
        claim.push(app("=>", &[&guard, &and(&all)]));
    }
    let premises = s.clone();
    s.assert_named("flow_back_fails", &not(&and(&claim)));
    Ok(Some(Certificate {
        lemmas: Vec::new(),
        claim: Claim::BackendFlow,
        name,
        query: two_checks(&premises, &s),
        inputs,
        refine: None,
    }))
}
