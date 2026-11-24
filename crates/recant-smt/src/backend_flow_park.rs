//! The parked stops of the branch pairs on a resident home register
//! (#784): in a program with memory or park flags, a pair may branch
//! directly on a resident variable's register `c` (`Layout::is_cond_reg`),
//! whose flag is the variable's own, so it may be parked. The flow lemma
//! with park flags ([`crate::backend_rules::parked_flow_lemma`]) takes a
//! path only where `c`'s flag is live; this lemma states the rest.
//!
//! **The stop.** From a path's start with BR 0 (forward), or from where
//! it ends (backward, with the PC and BR there), with `c`'s flag not the
//! live literal (every other flag free), the run stops with `TPark` at
//! the first word that names `c` (the template's other words name no
//! register), with the BR it has there, every register, flag and data
//! word unchanged. Which word and BR is found by running the template's
//! words with `c` parked ([`stops`]); Z3 proves the stop from every such
//! machine, on the words at their real indices, as the flow lemma does.
//!
//! **Undone stops.** A path that stops with `TCome` at a come-from it
//! reaches by a `BRA` (`cond-entry`, `far-entry`) ends at the machine
//! before the `CBNZ`, which is also its parked stop forward. Backward from
//! there the run undoes the `BRA`s and never names `c`: that end is
//! undone to the path's start (BR 0) by the forward parked stop lemma
//! and the spec's law R-STEP, as [`crate::sim_jumps`] argues for a
//! path's run.
//!
//! **Which pairs.** Only those whose `c` is not `Layout::cond`: the
//! condition register is a temporary, never parked, so its pairs keep
//! their lemmas alone. The lemma is proved once per canonical placement
//! ([`crate::backend_place`], `c` renamed to `r1`), as the flow lemma is,
//! so a certificate carries one for each canonical placement that some
//! real pair on a home register has ([`lemmas`]). With this lemma the
//! simulation splits a path's
//! start (or end) three ways on `c`'s flag ([`crate::sim_jumps`]): live
//! and each case by the flow lemma, else this stop, so no word runs.

use crate::backend_flow::Placed;
use crate::cert::{Certificate, Claim, two_checks};
use crate::pisa::{self, Image, Mach, Why};
use crate::pisa_merge::merged;
use crate::pisa_word::{Val, Words};
use crate::smtlib::{Script, Sort, and, app, eq, not};
use recant_backend::rules::flows::{Flow, flow};
use recant_emu::isa::Reg;
use recant_mir::ir::Dir;
use std::collections::{BTreeMap, BTreeSet};

/// A parked stop of a placed pair (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParkStop {
    /// The condition register, a resident home register.
    pub c: Reg,
    /// The direction of the run.
    pub dir: Dir,
    /// The PC and BR it starts from: a path's start and 0 (forward), or
    /// a path's end (backward).
    pub from: (u32, u32),
    /// The PC and BR of the machine at the stop, or (`undo`) at the
    /// path's start the run is undone to.
    pub at: (u32, u32),
    /// Backward only: the end is a forward parked stop, undone to the
    /// path's start by R-STEP (module doc), not a stop.
    pub undo: bool,
}

/// The parked stops of the placed pairs, by where they start: forward by
/// path start, backward by path end ([`crate::sim_jumps`]).
#[derive(Clone, Debug, Default)]
pub(crate) struct Parks {
    pub(crate) fwd: BTreeMap<u32, ParkStop>,
    pub(crate) back: BTreeMap<(u32, u32), ParkStop>,
    /// The threaded pairs' runs, their parked stops included
    /// ([`crate::backend_flow_pair`], #791).
    pub(crate) pairs: crate::backend_flow_pair::Pairs,
}

/// The template's words of `pl` at their real indices, every other word
/// 0 but a `HALT` at each landing.
fn image(f: &Flow, pl: &Placed) -> Result<Vec<u32>, String> {
    let words = crate::backend_place::words_in(f, pl, &|_| None)?;
    let ends: Vec<u32> = f
        .paths
        .iter()
        .map(|p| crate::backend_place::reach(pl, p.to))
        .filter(|r| !r.come)
        .map(|r| r.pc)
        .collect();
    let top = words.iter().map(|(a, _)| *a).chain(ends.iter().copied());
    let top = top
        .max()
        .ok_or_else(|| format!("{}: no code", pl.inst.flow))?;
    let mut prog = vec![0; top as usize + 1];
    let halt = recant_emu::asm::assemble("    HALT\n")
        .map_err(|e| e.to_string())?
        .machine
        .prog[0];
    for e in &ends {
        prog[*e as usize] = halt;
    }
    for (a, w) in &words {
        prog[*a as usize] = *w;
    }
    Ok(prog)
}

/// Where the run of `prog` in `dir` from `from` with `c` parked stops:
/// `None` unless it is one `TPark` stop.
fn find(prog: &[u32], c: Reg, dir: Dir, from: (u32, u32)) -> Option<(u32, u32)> {
    let mut s = Script::new();
    let mut w = Words::new(&mut s);
    let mut m = Mach::new(from.0, vec![Val::C(0); 32]);
    m.br = from.1;
    m.park[c.index()] = crate::machine::flag(Some(false));
    let img = Image {
        prog,
        mem: 0,
        free: &[],
    };
    let stops = pisa::run(&mut w, img, dir, vec![("true".to_string(), m)]).ok()?;
    match stops.as_slice() {
        [t] if t.why == Why::TPark => Some((t.m.pc, t.m.br)),
        _ => None,
    }
}

/// The condition register of `pl` under template `f`, if it has one (a
/// threaded pair states its parked stops itself:
/// [`crate::backend_flow_pair`]).
fn cond_of(f: &Flow, pl: &Placed) -> Option<Reg> {
    if crate::backend_flow_pair::is_pair(f) {
        return None;
    }
    let k = f.roles.iter().position(|r| *r == "c")?;
    Some(pl.inst.regs[k])
}

/// The parked stops of `pl` under template `f` (module doc): none unless
/// its `c` is a home register (not `cond`). Forward from each path's
/// start, backward from each path's end but one at its own start.
pub fn stops(f: &Flow, pl: &Placed, cond: Reg) -> Result<Vec<ParkStop>, String> {
    match cond_of(f, pl) {
        Some(c) if c != cond => stops_on(f, pl, c),
        _ => Ok(Vec::new()),
    }
}

/// [`stops`] of `pl` on its condition register `c`, whatever it is.
fn stops_on(f: &Flow, pl: &Placed, c: Reg) -> Result<Vec<ParkStop>, String> {
    let prog = image(f, pl)?;
    let (mut fwd, mut back) = (BTreeSet::new(), BTreeSet::new());
    for p in f.paths {
        let start = pl.at[p.from.0] + p.from.1 as u32;
        let r = crate::backend_place::reach(pl, p.to);
        fwd.insert((start, 0));
        if (r.pc, r.br) != (start, 0) {
            back.insert((r.pc, r.br));
        }
    }
    let all = fwd
        .into_iter()
        .map(|a| (Dir::Forward, a))
        .chain(back.into_iter().map(|a| (Dir::Backward, a)));
    let mut out: Vec<ParkStop> = Vec::new();
    for (dir, from) in all {
        let at = find(&prog, c, dir, from);
        // backward, a forward parked stop's machine is undone to its start
        let mut starts = out
            .iter()
            .filter(|s| s.dir == Dir::Forward && s.at == from)
            .map(|s| s.from);
        let start = starts.next();
        if starts.next().is_some() {
            return Err(format!(
                "{}: multiple forward parked stops share {from:?}",
                pl.inst.flow
            ));
        }
        let (at, undo) = match (at, start) {
            (Some(at), _) => (at, false),
            (None, Some(s)) if dir == Dir::Backward => (s, true),
            _ => continue,
        };
        out.push(ParkStop {
            c,
            dir,
            from,
            at,
            undo,
        });
    }
    Ok(out)
}

/// The parked stops of every placed pair of `placed` (condition register
/// `cond`), by start; a start two pairs state differently is left out.
pub(crate) fn parks(placed: &BTreeSet<Placed>, cond: Reg) -> Result<Parks, String> {
    let (mut fwd, mut back) = (BTreeMap::new(), BTreeMap::new());
    for pl in placed {
        let Some(f) = flow(&pl.inst.flow) else {
            continue;
        };
        let real = stops(f, pl, cond)?;
        if !real.is_empty() {
            let (canon, pi) = crate::backend_place::canonical(pl)?;
            let c_canon = cond_of(f, &canon)
                .ok_or_else(|| format!("{}: canonical placement has no `c`", pl.inst.flow))?;
            let (Some(&c0), Some(&g0)) = (canon.at.first(), pl.at.first()) else {
                return Err(format!("{}: no pieces", pl.inst.flow));
            };
            let d = g0.wrapping_sub(c0);
            let shifted: Vec<ParkStop> = stops_on(f, &canon, c_canon)?
                .into_iter()
                .map(|s| {
                    let mapped = pi
                        .get(&s.c.bits())
                        .copied()
                        .ok_or_else(|| format!("{}: unmapped `c` {}", pl.inst.flow, s.c))?;
                    Ok(ParkStop {
                        c: Reg::from_bits(mapped),
                        dir: s.dir,
                        from: (s.from.0.wrapping_add(d), s.from.1),
                        at: (s.at.0.wrapping_add(d), s.at.1),
                        undo: s.undo,
                    })
                })
                .collect::<Result<_, String>>()?;
            if shifted != real {
                return Err(format!(
                    "{}: real parked stops {real:?} differ from canonical {shifted:?}",
                    pl.inst.flow
                ));
            }
        }
        for s in real {
            match s.dir {
                Dir::Forward => fwd.entry(s.from.0).or_insert_with(Vec::new).push(s),
                Dir::Backward => back.entry(s.from).or_insert_with(Vec::new).push(s),
            }
        }
    }
    let one = |v: Vec<ParkStop>| v.iter().all(|s| *s == v[0]).then(|| v[0]);
    Ok(Parks {
        pairs: crate::backend_flow_pair::pairs(placed)?,
        fwd: fwd
            .into_iter()
            .filter_map(|(k, v)| Some((k, one(v)?)))
            .collect(),
        back: back
            .into_iter()
            .filter_map(|(k, v)| Some((k, one(v)?)))
            .collect(),
    })
}

/// The parked stop lemma of the canonical placement `pl` (module doc),
/// on its condition register; `None` for a pair with no parked stop.
pub fn lemma(pl: &Placed) -> Result<Option<Certificate>, String> {
    let f =
        flow(&pl.inst.flow).ok_or_else(|| format!("{}: not a flow of the table", pl.inst.flow))?;
    let Some(c) = cond_of(f, pl) else {
        return Ok(None);
    };
    let stops: Vec<ParkStop> = stops_on(f, pl, c)?
        .into_iter()
        .filter(|s| !s.undo)
        .collect();
    lemma_with(f, pl, &stops, true)
}

/// The parked stop lemmas a certificate carries: of each canonical
/// placement of `canon` (the flow lemmas' instances) that some real pair
/// of `placed` on a home register (its `c` not `cond`) has.
pub fn lemmas(
    placed: &BTreeSet<Placed>,
    canon: &BTreeSet<Placed>,
    cond: Reg,
) -> Result<Vec<Certificate>, String> {
    let mut homes = BTreeSet::new();
    for pl in placed {
        let home = flow(&pl.inst.flow)
            .and_then(|f| cond_of(f, pl))
            .is_some_and(|c| c != cond);
        if home {
            homes.insert(crate::backend_place::canonical(pl)?.0);
        }
    }
    let mut out = Vec::new();
    for pl in canon.iter().filter(|pl| homes.contains(*pl)) {
        out.extend(lemma(pl)?);
    }
    Ok(out)
}

/// [`lemma`] with the code of template `f` and the stops `stops` (the
/// table's, or wrong ones: a near miss); with `premise` false, the claim
/// leaves out that `c`'s flag is not live (a near miss too).
pub fn lemma_with(
    f: &Flow,
    pl: &Placed,
    stops: &[ParkStop],
    premise: bool,
) -> Result<Option<Certificate>, String> {
    if stops.is_empty() {
        return Ok(None);
    }
    let i = &pl.inst;
    let name = format!("flow {} {:?} at {:?} parked stop", i.flow, i.regs, pl.at);
    let prog = image(f, pl)?;
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt backend flow parked stop lemma: {name}\nclaim: from any machine at a path's start with BR 0 (forward) or at its end (backward) with a free flag on every register, the condition register's not live, the run stops with TPark at the stated word with the stated BR, every register, flag and data word unchanged\nthe first check-sat must be sat, the second unsat"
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
    let park = crate::backend_rules_park::flags(&mut s, &[], &mut inputs);
    let zero = Val::C(0).term();
    let mut claim = Vec::new();
    let mut w = Words::new(&mut s);
    for b in stops {
        let guard = match premise {
            true => not(&eq(&park[b.c.index()], &crate::machine::live())),
            false => "true".to_string(),
        };
        let mut m = Mach::new(b.from.0, start.clone());
        m.br = b.from.1;
        m.park.clone_from(&park);
        for (a, x) in &mem {
            m.mem.insert(*a, Val::T(x.clone()));
        }
        let img = Image {
            prog: &prog,
            mem: mem.len(),
            free: &[],
        };
        let ends =
            pisa::run(&mut w, img, b.dir, vec![(guard.clone(), m)]).map_err(|e| e.to_string())?;
        let done: Vec<_> = ends
            .iter()
            .filter(|t| t.why == Why::TPark && (t.m.pc, t.m.br) == b.at)
            .collect();
        let fin = merged(&mut w, &done);
        let mut all = vec![fin.any.clone()];
        all.extend((1..32).map(|n| eq(&fin.regs[n], &start[n].term())));
        all.extend((0..32).map(|n| eq(&fin.park[n], &park[n])));
        let addrs: BTreeSet<u32> = mem.keys().chain(fin.mem.keys()).copied().collect();
        for a in addrs {
            let got = fin.mem.get(&a).unwrap_or(&zero);
            all.push(eq(got, mem.get(&a).unwrap_or(&zero)));
        }
        claim.push(app("=>", &[&guard, &and(&all)]));
    }
    let premises = s.clone();
    s.assert_named("flow_park_fails", &not(&and(&claim)));
    Ok(Some(Certificate {
        lemmas: Vec::new(),
        claim: Claim::BackendFlow,
        name,
        query: two_checks(&premises, &s),
        inputs,
        refine: None,
    }))
}
