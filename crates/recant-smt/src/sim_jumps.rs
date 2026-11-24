//! The branch pairs' paths as the simulation certificates run them
//! (#216, #231, #233): forward from a path's start to its end, backward
//! from its end to its start, each by the path's flow lemma, with no word
//! of the path run. The argument is stated here once.
//!
//! **What a lemma gives.** Each placed pair's flow lemma
//! ([`crate::backend_rules::flow_lemma`], once per template and relative
//! shape: [`crate::backend_place`]), which `backend-sim` and
//! `backend-back-sim` both carry, says of each path of its template
//! ([`recant_backend::rules::flows::Path`]): from any machine at the
//! path's start with BR 0 whose condition register is as the path's case
//! says, the run ends where the path ends ([`Reach`]), every register and
//! data word unchanged: it reaches a landing with BR 0, or (a come-from's
//! path) it stops with `TCome` at the come-from the template states, with
//! the machine before that step at the come-from's index and with the BR
//! the template states. Branch words read only the condition register,
//! BR and the PC, so the rest of the machine (the stack, the calls in
//! progress) is free too, as the simulation uses it.
//!
//! **With park flags** (#386). A program with memory or park flags
//! carries each pair's lemma with park flags instead
//! ([`crate::backend_rules::parked_flow_lemma`]): from a free flag on
//! every register, the condition register's live, the same ends, with
//! every flag unchanged too. Its words name no register but the condition
//! register, so no other flag is checked on the path. Where the condition
//! register's flag is the live literal (`Layout::cond` is a temporary,
//! never a home, and no step parks it) a path is taken as before. A pair
//! on a resident home register (#784) has that variable's flag, which may
//! be parked: there the start (or end) splits three ways, each case under
//! the flag live by the flow lemma, else `TPark` at the first word that
//! names the register by the parked stop lemma
//! ([`crate::backend_flow_park`]), so no word runs. Elsewhere its words
//! run, counted ([`crate::sim_backend::fallbacks`]). With the flag live,
//! the R-STEP argument below is the same, and the machine handed on keeps
//! its flags, as the lemma says the run does; the parked stop is the
//! real run's own stop, as the lemma says.
//!
//! **Forward** ([`jumps`], [`jumped`]). At a path's start with BR 0, the
//! hook ([`crate::sim_call::Segment`]) puts the path at each end of that
//! start, under its case of the condition register, with the start's
//! machine: a landing as [`Replaced::Run`] at the landing, a stop as
//! [`Replaced::Stop`] with `TCome` and the stop's machine. So the stop is
//! the one the run's own step gives: the same kind, the same machine, and
//! the same instruction (the word at its PC,
//! [`crate::pisa_hook::Ends::stopped`]). The cases at one start must be
//! one per machine, on one condition register, and cover every machine,
//! else the start's words run: a machine no case covers would go nowhere,
//! and the claim would hold of it with nothing shown.
//!
//! **Backward** ([`landings`], [`undone`]). Let `X` be a machine where a
//! path ends (its PC and BR as [`Reach`] says) with the condition register
//! as the path's case, and `M0` the same machine at the path's start with
//! BR 0. By the lemma, the forward run from `M0` reaches `X`, every step
//! running: a stop's machine is the machine before the stopping step (the
//! spec's `restop` leaves it as it was), so the steps to it all run. None
//! of them is a horizon: the encoder models none (`pisa_step` refuses
//! `BURN`, `IN_EXCH`, `OUT_COMMIT`), so a proved lemma's run has none. The
//! spec's law R-STEP (`fwd_then_bwd`, spec/isa/LAWS.bend, proved for every
//! machine): a forward step that runs, from a machine whose next
//! instruction is not a horizon, followed by a backward step, gives the
//! machine back; and the backward step is a function. So by induction over
//! the forward run `M0, ..., Mn = X`, the backward run from `X` passes
//! `M(n-1)`, ..., and reaches `M0`. At `X` the hook ([`crate::sim_back`])
//! puts the path at the path's start with `M0`. A stop and a landing are
//! the same to this argument: each is a state the forward run reaches.
//! The backward run starts at every forward stop's machine (the backward
//! claim states it so), so a come-from's stop is undone this way too. A
//! path that stops at its own start (it falls into a come-from that fails
//! at once) has no step to undo: it is left out. The cases at one end must
//! be one per machine and on one condition register, else the end's words
//! run; a case the paths do not cover is no outcome, so it arrives nowhere
//! and the claim must show it cannot happen, as word by word.
//!
//! **Why the hook may skip the words between.** Each outcome is a machine
//! that the real run reaches from the machine the hook was given (forward:
//! the path's end, or its stop, which the real run stops with; backward:
//! the path's start), under its case. So the hook's choices at the states
//! it skips cannot make a claim hold of a run that does not happen; and
//! forward the cases cover every machine, so no run is left out.

use crate::backend_flow::Placed;
use crate::backend_flow_pair::is_pair;
use crate::backend_flow_park::ParkStop;
use crate::backend_place::{Reach, reach};
use crate::pisa::{Mach, Why};
use crate::pisa_hook::Replaced;
use crate::pisa_word::{Cond, Val};
use crate::smtlib::{and, eq, not};
use recant_backend::rules::flows::{When, flow};
use recant_emu::isa::Reg;
use std::collections::{BTreeMap, BTreeSet};

/// Paths that share a start (or an end): the condition register, and each
/// case with what the path gives.
pub(crate) type Cases<T> = (Option<Reg>, Vec<(When, T)>);

/// The paths of the placed pairs by start index: each case with where its
/// path ends ([`jumps`]).
pub(crate) type Jumps = BTreeMap<u32, Cases<Reach>>;

/// The paths of the placed pairs by where they end (the PC and BR there):
/// each case with its path's start ([`landings`]).
pub(crate) type Landings = BTreeMap<(u32, u32), Cases<u32>>;

/// One path of a placed pair: its condition register, case, start and
/// end.
type Each = (Option<Reg>, When, u32, Reach);

/// Every path of the placed pairs `placed`.
fn each(placed: &BTreeSet<Placed>) -> Vec<Each> {
    let mut out = Vec::new();
    for pl in placed {
        // a threaded pair's runs are its own (`crate::backend_flow_pair`)
        let Some(f) = flow(&pl.inst.flow).filter(|f| !is_pair(f)) else {
            continue;
        };
        let c = f
            .roles
            .iter()
            .position(|r| *r == "c")
            .map(|k| pl.inst.regs[k]);
        for p in f.paths {
            let start = pl.at[p.from.0] + p.from.1 as u32;
            out.push((c, p.when, start, reach(pl, p.to)));
        }
    }
    out
}

/// Are the cases `ps` one per machine (at most one `NonZero` and one
/// `Zero`, or one `Any` alone) on one condition register, and, with
/// `cover`, one for every machine?
fn one_each(ps: &[(Option<Reg>, When)], cover: bool) -> bool {
    let n = |w: When| ps.iter().filter(|p| p.1 == w).count();
    let one_c = ps.iter().all(|p| p.0 == ps[0].0);
    let disjoint =
        n(When::NonZero) <= 1 && n(When::Zero) <= 1 && (n(When::Any) == 0 || ps.len() == 1);
    let covers = n(When::Any) == 1 || (n(When::NonZero) == 1 && n(When::Zero) == 1);
    one_c && disjoint && (covers || !cover)
}

/// Group `paths` by `key` and keep each group whose cases are one per
/// machine ([`one_each`]).
fn grouped<K: Ord, T>(
    paths: impl Iterator<Item = (K, (Option<Reg>, When, T))>,
    cover: bool,
) -> BTreeMap<K, Cases<T>> {
    let mut all: BTreeMap<K, Vec<(Option<Reg>, When, T)>> = BTreeMap::new();
    for (k, p) in paths {
        all.entry(k).or_default().push(p);
    }
    all.into_iter()
        .filter(|(_, ps)| one_each(&ps.iter().map(|p| (p.0, p.1)).collect::<Vec<_>>(), cover))
        .map(|(k, ps)| {
            let c = ps[0].0;
            (k, (c, ps.into_iter().map(|p| (p.1, p.2)).collect()))
        })
        .collect()
}

/// The paths of the placed pairs `placed` (their lemmas: every path of
/// each, landings and stops) by start, for the forward run (module doc).
/// A start whose cases are not one for each machine is left out: its
/// words run.
pub(crate) fn jumps(placed: &BTreeSet<Placed>) -> Jumps {
    grouped(
        each(placed).into_iter().map(|(c, w, s, r)| (s, (c, w, r))),
        true,
    )
}

/// The paths of the placed pairs `placed` by end, for the backward run
/// (module doc): every path but one that stops at its own start. An end
/// whose cases overlap or read two condition registers is left out: its
/// words run.
pub(crate) fn landings(placed: &BTreeSet<Placed>) -> Landings {
    let paths = each(placed)
        .into_iter()
        .filter(|(_, _, s, r)| (r.pc, r.br) != (*s, 0))
        .map(|(c, w, s, r)| ((r.pc, r.br), (c, w, s)));
    grouped(paths, false)
}

/// The condition of case `when` on the condition register `c` of `m`.
fn case(m: &Mach, c: Option<Reg>, when: When) -> Cond {
    let zero = Val::C(0).term();
    let x = c.map(|c| m.regs[c.index()].term()).unwrap_or_default();
    match when {
        When::Any => Cond::K(true),
        When::NonZero => Cond::S(not(&eq(&x, &zero))),
        When::Zero => Cond::S(eq(&x, &zero)),
    }
}

/// Is the condition register `c` of `m` live, as a literal? A path's
/// lemma with park flags takes its condition register live (#386,
/// [`crate::backend_rules::flow_lemma`]); with every flag live (words
/// alone) it always is.
fn live(m: &Mach, c: Option<Reg>) -> bool {
    c.is_none_or(|c| m.park[c.index()] == crate::machine::live())
}

/// The parked stop for `m` on condition register `c`: `Some(None)` where
/// `c`'s flag is the live literal (no stop), `Some(Some(stop))` where it
/// is not and `park` states the stop on `c`, else `None` (the words run).
fn parked<'p>(
    m: &Mach,
    c: Option<Reg>,
    park: Option<&'p ParkStop>,
) -> Option<Option<&'p ParkStop>> {
    match live(m, c) {
        true => Some(None),
        false => park.filter(|p| Some(p.c) == c).map(Some),
    }
}

/// `out` split on the parked stop `park` (module doc): each case under
/// `c`'s flag live, and `TPark` at the stop's machine where it is not.
fn split(m: &Mach, park: Option<&ParkStop>, out: Vec<(Cond, Replaced)>) -> Vec<(Cond, Replaced)> {
    let Some(p) = park else {
        return out;
    };
    let flag = &m.park[p.c.index()];
    let ok = live_cond(flag);
    let mut out: Vec<(Cond, Replaced)> = out
        .into_iter()
        .map(|(k, x)| (conj(k, &ok), x))
        .filter(|(k, _)| *k != Cond::K(false))
        .collect();
    let mut here = m.clone();
    (here.pc, here.br) = p.at;
    let x = match p.undo {
        true => Replaced::Run(here),
        false => Replaced::Stop(Why::TPark, here),
    };
    out.push((Cond::S(crate::machine::parked(flag)), x));
    out
}

/// `flag` is live, as a term: not folded where it is a literal, so the
/// cases' paths still reach their block starts (the segment's runs).
fn live_cond(flag: &str) -> Cond {
    Cond::S(eq(flag, &crate::machine::live()))
}

/// `a ∧ b`, folded.
fn conj(a: Cond, b: &Cond) -> Cond {
    match (a, b) {
        (Cond::K(false), _) | (_, Cond::K(false)) => Cond::K(false),
        (Cond::K(true), k) => k.clone(),
        (k, Cond::K(true)) => k,
        (Cond::S(x), Cond::S(y)) => Cond::S(and(&[x, y.clone()])),
    }
}

/// Forward: the outcomes of the paths `j` from their start `m`, each
/// under its case: the machine at a landing, or the stop's machine with
/// `TCome`. `None` unless BR is 0 (a path starts with BR 0) and the
/// condition register's flag is live, or its parked stop `park` is
/// stated (then split three ways, module doc); else its words run.
pub(crate) fn jumped(
    m: &Mach,
    (c, paths): &Cases<Reach>,
    park: Option<&ParkStop>,
) -> Option<Vec<(Cond, Replaced)>> {
    if m.br != 0 {
        return None;
    }
    let park = parked(m, *c, park)?;
    let out = paths.iter().map(|(when, r)| {
        let mut end = m.clone();
        (end.pc, end.br) = (r.pc, r.br);
        let out = match r.come {
            true => Replaced::Stop(Why::TCome, end),
            false => Replaced::Run(end),
        };
        (case(m, *c, *when), out)
    });
    Some(split(m, park, out.collect()))
}

/// Backward: the outcomes of the paths of `landings` that end where `m`
/// is (the path's own PC `pc`, and `m`'s BR), each under its case: the
/// machine at the path's start, BR 0. `None` when no path ends there, or
/// when the condition register's flag is not live and no parked stop
/// `park` is stated (its words run); with one, split three ways.
pub(crate) fn undone(
    landings: &Landings,
    pc: u32,
    m: &Mach,
    park: Option<&ParkStop>,
) -> Option<Vec<(Cond, Replaced)>> {
    let (c, paths) = landings.get(&(pc, m.br))?;
    let park = parked(m, *c, park)?;
    let out = paths.iter().map(|(when, start)| {
        let mut back = m.clone();
        (back.pc, back.br) = (*start, 0);
        (case(m, *c, *when), Replaced::Run(back))
    });
    Some(split(m, park, out.collect()))
}

/// Do the cases of the paths of `landings` that end where `m` is (its own
/// PC `pc`) cover every machine (one `Any`, or both `NonZero` and
/// `Zero`)? The backward form runs the words where they do not
/// ([`crate::sim_undo`]).
pub(crate) fn covers(landings: &Landings, pc: u32, m: &Mach) -> bool {
    let Some((_, paths)) = landings.get(&(pc, m.br)) else {
        return false;
    };
    let has = |x: When| paths.iter().any(|(w, _)| *w == x);
    has(When::Any) || (has(When::NonZero) && has(When::Zero))
}

/// Backward: at a path end whose cases do not cover every machine (one
/// path ends there, BR 0), the stop of the other case as its backward
/// stop lemma says ([`crate::backend_flow_back`], #444): `TCome` at the
/// path's `BNZ` with the BR the lemma states, the machine as at the end,
/// its PC past the `BNZ` by that BR; under `c`'s flag live too where it
/// is not the live literal and `parked` (its parked stop is stated:
/// [`undone`]). `None` where no lemma states it (the words run there).
pub(crate) fn stopped(
    stops: &crate::sim_backend::BackStops,
    landings: &Landings,
    (pc, parked): (u32, bool),
    m: &Mach,
) -> Option<(Cond, Replaced)> {
    if m.br != 0 {
        return None;
    }
    let (c, paths) = landings
        .get(&(pc, 0))
        .filter(|(c, _)| parked || live(m, *c))?;
    let [(when, start)] = paths.as_slice() else {
        return None;
    };
    let b = stops
        .get(&pc)?
        .iter()
        .find(|b| Some(b.c) == *c && b.when == *when && b.start == *start)?;
    let mut here = m.clone();
    here.br = b.br;
    here.pc = b.start.wrapping_add(if b.br == 0 { 1 } else { b.br });
    let other = match case(m, *c, *when) {
        Cond::S(x) => Cond::S(not(&x)),
        Cond::K(k) => Cond::K(!k),
    };
    // under the flag live where it is not the live literal (unchanged
    // where it is, as before #784)
    let other = match live(m, *c) {
        true => other,
        false => conj(other, &live_cond(&m.park[b.c.index()])),
    };
    Some((other, Replaced::Stop(Why::TCome, here)))
}

#[cfg(test)]
#[path = "sim_jumps_guards.rs"]
mod guards;
