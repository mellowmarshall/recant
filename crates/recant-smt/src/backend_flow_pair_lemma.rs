//! The lemma of a threaded pair (#791, [`crate::backend_flow_pair`]):
//! every case of its runs ([`runs`]), forward and backward, proved by Z3
//! on the template's words at their real indices.
//!
//! **The claim.** From any machine at a case's start (its PC and BR),
//! every register and two data words free, a free flag on every register,
//! where the case's atoms hold, the run (in the case's direction) ends as
//! the case says: it reaches its PC with BR 0, or stops with `TCome` or
//! `TPark` with the PC and BR it states; every register, flag and data
//! word unchanged. With `c` live and `d` parked forward, the `TPark` at
//! `t` has the jump's offset `t - s` in flight in BR (and backward with
//! `d` live and `c` parked, the `TPark` before `s` has it too).
//!
//! **The image.** The words at their indices, every other word 0. A run
//! ends at a landing of its direction once it has stepped (a cut, as
//! the simulation's block starts are): so a landing may be the other
//! word of the pair (`t` just after `s`, or `s` just after `t`), and a
//! start there runs its first step. A case lands where its run is cut
//! at its PC with BR 0.
//!
//! The lemma is proved once per canonical placement
//! ([`crate::backend_place`]): `c` and `d` renamed to `r1` and `r2`, or
//! both to `r1` where they are one register. A case whose atoms clash
//! there is not in the runs, so nothing is proved from a false premise.

use crate::backend_flow::Placed;
use crate::backend_flow_pair::{Atom, Out, Runs, runs};
use crate::cert::{Certificate, Claim, two_checks};
use crate::pisa::{self, Image, Mach, PisaError};
use crate::pisa_hook::{At, Hook};
use crate::pisa_merge::merged;
use crate::pisa_word::{Val, Words};
use crate::smtlib::{Script, Sort, and, app, eq, not};
use recant_backend::rules::flows::{Flow, flow};
use recant_mir::ir::Dir;
use std::collections::{BTreeMap, BTreeSet};

/// The lemma of the canonical placed pair `pl` (module doc).
pub fn lemma(pl: &Placed) -> Result<Certificate, String> {
    let f = flow(&pl.inst.flow).ok_or_else(|| format!("{}: not in the table", pl.inst.flow))?;
    lemma_with(f, pl, &runs(pl)?)
}

/// [`lemma`] with the words of template `f` and the runs `r` (the
/// table's, or wrong ones: a near miss).
pub fn lemma_with(f: &Flow, pl: &Placed, r: &Runs) -> Result<Certificate, String> {
    let i = &pl.inst;
    let name = format!("flow {} {:?} at {:?} pair", i.flow, i.regs, pl.at);
    let words = crate::backend_place::words_in(f, pl, &|_| None)?;
    let code: BTreeSet<u32> = words.iter().map(|(a, _)| *a).collect();
    let lands = |cases: &[(u32, Vec<crate::backend_flow_pair::Case>)]| -> BTreeSet<u32> {
        let outs = cases.iter().flat_map(|(_, v)| v.iter().map(|x| x.out));
        outs.filter_map(|o| match o {
            Out::Land(p) => Some(p),
            Out::Stop(..) => None,
        })
        .collect()
    };
    let back: Vec<_> = r.back.iter().map(|((p, _), v)| (*p, v.clone())).collect();
    let (fwd_lands, back_lands) = (lands(&r.fwd), lands(&back));
    let top = code.iter().max().ok_or("no code")?;
    let mut prog = vec![0; *top as usize + 1];
    for (a, w) in &words {
        prog[*a as usize] = *w;
    }
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt backend flow pair lemma: {name}\nclaim: from any machine at a case's start (its PC and BR) with a free flag on every register where the case's atoms hold, the run in its direction reaches the stated PC with BR 0, or stops with TCome or TPark at the stated PC and BR, every register, flag and data word unchanged\nthe first check-sat must be sat, the second unsat"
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
    let live = crate::machine::live();
    let atom = |a: &Atom| match *a {
        Atom::Zero(r, z) => {
            let x = eq(&start[r.index()].term(), &zero);
            if z { x } else { not(&x) }
        }
        Atom::Live(r, l) => {
            let x = eq(&park[r.index()], &live);
            if l { x } else { not(&x) }
        }
    };
    let starts = r
        .fwd
        .iter()
        .map(|(pc, cases)| (Dir::Forward, (*pc, 0), cases))
        .chain(r.back.iter().map(|(at, cases)| (Dir::Backward, *at, cases)));
    let mut claim = Vec::new();
    let mut w = Words::new(&mut s);
    for (dir, (pc, br), cases) in starts {
        for x in cases {
            let guard = and(&x.atoms.iter().map(atom).collect::<Vec<_>>());
            let mut m = Mach::new(pc, start.clone());
            m.br = br;
            m.park.clone_from(&park);
            for (a, v) in &mem {
                m.mem.insert(*a, Val::T(v.clone()));
            }
            let img = Image {
                prog: &prog,
                mem: mem.len(),
                free: &[],
            };
            let at = match dir {
                Dir::Forward => &fwd_lands,
                Dir::Backward => &back_lands,
            };
            let mut hook = Lands { dir, at };
            let start_m = vec![(guard.clone(), m)];
            let ends = pisa::run_hooked(&mut w, img, dir, start_m, &mut hook)
                .map_err(|e| e.to_string())?;
            let done: Vec<_> = match x.out {
                Out::Land(p) => ends
                    .cuts
                    .iter()
                    .filter(|t| (t.m.pc, t.m.br) == (p, 0))
                    .collect(),
                Out::Stop(why, p, b) => ends
                    .stops
                    .iter()
                    .filter(|t| t.why == why && (t.m.pc, t.m.br) == (p, b))
                    .collect(),
            };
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
    }
    let premises = s.clone();
    s.assert_named("flow_pair_fails", &not(&and(&claim)));
    Ok(Certificate {
        lemmas: Vec::new(),
        claim: Claim::BackendFlow,
        name,
        query: two_checks(&premises, &s),
        inputs,
        refine: None,
    })
}

/// The hook of a case's run: a cut at a landing of its direction, BR 0,
/// once the path has stepped (module doc).
struct Lands<'a> {
    dir: Dir,
    at: &'a BTreeSet<u32>,
}

impl Hook for Lands<'_> {
    fn at(&mut self, _: &mut Words, _: &str, m: &Mach, fresh: bool) -> Result<At, PisaError> {
        // backward, `m` is at the next index to undo: its own PC is past it
        let pc = match self.dir {
            Dir::Forward => m.pc,
            Dir::Backward => m.pc.wrapping_add(if m.br == 0 { 1 } else { m.br }),
        };
        Ok(match !fresh && m.br == 0 && self.at.contains(&pc) {
            true => At::Cut,
            false => At::Step,
        })
    }
}
