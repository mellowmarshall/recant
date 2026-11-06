//! The backward claim of a segment of a backend simulation certificate
//! ([`crate::sim_backend::backend_back`]): the PISA-T run backward from
//! wherever the forward segment of a block ends gives back the machine the
//! segment started from.
//!
//! The backward starts are every end of the forward segment: the paths
//! that reached a cut point, the paths that stopped (a stop leaves the
//! machine as before its step), and the calls whose callee stopped
//! (backward from there by the callee's own claim: from the machine at the
//! callee's entry). A backward path stops at the first cut point it
//! reaches outside calls: the code's block starts, and a procedure's exit.
//!
//! **Calls.** A backward path reaches a callee's return `SWAPBR` when it
//! has undone the code after the call. There it must hold the machine the
//! forward summary put at the callee's exit ([`crate::sim_call::Summary`],
//! an obligation of the segment). The callee's own certificate, by
//! induction over depth, says that the backward run from that machine
//! gives back the machine at the callee's entry; so the path goes on from
//! there. The forward summary is the callee's `backend-sim` claim, which
//! holds when the R-MIR call ends: like `backend-sim`, this is partial
//! correctness.
//!
//! **Spans undone without a lemma of their own (#231).** At a span's end,
//! with the machine `E` as the span's start needs ([`crate::sim_call::effect`]),
//! the hook puts the path at the span's start with `M`, the effect undone:
//! the update `x op= e` becomes `x op' e` (`rmir_word::undoing`; `e` does
//! not read `x`), a swap swaps again, and condition code takes the
//! condition register the other way. That the backward run of the span's
//! words from `E` reaches its start with exactly `M` needs no backward
//! lemma and no solver:
//! 1. The effect of `M` is `E`: `undoing` undoes the encoding's update
//!    (the `folds` test), and the shared [`Known`] gives the word before
//!    back as the same term. `M` meets the span's start, since it differs
//!    from `E` only in a home or the condition register.
//! 2. So the forward run of the span's words from `M` reaches the span's
//!    end with `E`, on every path, every step running (no stop): the
//!    forward claim `backend-sim` uses, from the forward rule lemmas that
//!    this certificate carries ([`crate::backend_rules::lemma`]: each
//!    instance's run reaches its end with BR 0 from any machine with its
//!    temporaries 0) composed by the structural check.
//! 3. None of those steps is a horizon: the encoder models none
//!    (`pisa_step` refuses `BURN`, `IN_EXCH`, `OUT_COMMIT`), so a proved
//!    lemma's run has none.
//! 4. The spec's law R-STEP (`fwd_then_bwd`, spec/isa/LAWS.bend, proved
//!    for every machine): a forward step that runs, from a machine whose
//!    next instruction is not a horizon, followed by a backward step,
//!    gives the machine back. The backward step is a function, so by
//!    induction over the forward run `M = M0, ..., Mn = E`, the backward
//!    run from `E` passes `M(n-1)`, ..., and reaches `M0 = M` at the span's
//!    start, BR 0.
//!
//! This is what the backward rule lemmas (`rule-back`, #183) proved with
//! Z3 for each instance; they followed from the forward lemmas, so they
//! are gone.
//!
//! **Branch pairs backward, by the same argument (#231).** A landing path
//! of a placed pair (every path of its template that does not stop with
//! `TCome`) has a forward flow lemma, which this certificate carries
//! ([`crate::backend_rules::flow_lemma`], placed by `backend_place`): from
//! any machine at the path's start with BR 0 whose condition register is
//! as the path's case says, the run reaches the path's end, BR 0, with
//! every register and data word unchanged (branch words read only the
//! condition register and BR, so the rest of the machine is free, as
//! `backend-sim` uses it). At a path's end with BR 0 ([`landings`]), the
//! hook puts the path at the start of each path that ends there, under
//! that path's case, with the same machine; by steps 3 and 4 above, the
//! backward run from the end reaches that start with that machine. Two
//! conditions keep the outcomes one per machine: the cases at one end
//! must not overlap and must read one condition register, else the end's
//! words run. Each outcome is a machine the real backward run reaches, so
//! the hook's choices at the states it skips (the steps between) cannot
//! make an arrival false; a case the paths do not cover (a cond-jump's
//! landing with the register 0) is no outcome, so it arrives nowhere and
//! the claim must show it cannot happen, as word by word.
//!
//! The backward run of every other word (the come-froms' `TCome` stops,
//! the call sites, the entry and exit code) is the encoding's.

use crate::backend_cert::BackendError;
use crate::backend_flow::{Jumps, Placed};
use crate::backend_struct::Span;
use crate::pisa::{self, Mach, PisaError, Stop};
use crate::pisa_hook::{At, Ends, Hook, Replaced};
use crate::pisa_merge::merged;
use crate::pisa_word::{Cond, Words};
use crate::rmir_word::Known;
use crate::sim_backend::Query;
use crate::sim_call::{Callee, Made, Place, Summary, effect, jumped};
use crate::sim_relation::Frame;
use crate::smtlib::{and, app, eq};
use recant_backend::rules::flows::{When, flow};
use recant_mir::ir::Dir;
use std::collections::{BTreeMap, BTreeSet};

/// The landing paths of the placed pairs `placed`, reversed: by each
/// path's end, the condition register and each case with the path's
/// start. The backward run takes them as the module doc says. An end
/// whose cases overlap (two paths of one case, `Any` with another) or
/// whose paths name two condition registers is left out: its words run.
pub(crate) fn landings(placed: &BTreeSet<Placed>) -> Jumps {
    let mut all: BTreeMap<u32, Vec<_>> = BTreeMap::new();
    for pl in placed {
        let Some(f) = flow(&pl.inst.flow) else {
            continue;
        };
        let c = f
            .roles
            .iter()
            .position(|r| *r == "c")
            .map(|k| pl.inst.regs[k]);
        for p in f.paths {
            if let Some((q, j)) = p.to {
                let start = pl.at[p.from.0] + p.from.1 as u32;
                all.entry(pl.at[q] + j as u32)
                    .or_default()
                    .push((c, p.when, start));
            }
        }
    }
    let disjoint = |ps: &[(Option<recant_emu::isa::Reg>, When, u32)]| {
        let n = |w: When| ps.iter().filter(|p| p.1 == w).count();
        let one_c = ps.iter().all(|p| p.0 == ps[0].0);
        one_c && n(When::NonZero) <= 1 && n(When::Zero) <= 1 && (n(When::Any) == 0 || ps.len() == 1)
    };
    all.into_iter()
        .filter(|(_, ps)| disjoint(ps))
        .map(|(end, ps)| (end, (ps[0].0, ps.iter().map(|p| (p.1, p.2)).collect())))
        .collect()
}

impl Query<'_> {
    /// The backward claims of the segment of block `k` of code `ci`, which
    /// started from `words` in the homes and the frame `start`, and whose
    /// forward run ended in `ends` (its calls in `made`).
    pub(crate) fn backward(
        &self,
        w: &mut Words,
        ci: usize,
        k: usize,
        (ends, made, known): (Ends, Made, Known),
        (words, start): (&[String], &Frame),
    ) -> Result<Vec<String>, BackendError> {
        let code = &self.rel.codes[ci];
        let at = code.starts[k];
        let cuts: BTreeSet<u32> = code
            .starts
            .iter()
            .copied()
            .chain(code.entry.map(|_| code.exit))
            .collect();
        let exits: BTreeMap<u32, Callee> = self.callees.values().map(|c| (c.exit, *c)).collect();
        // a stop at the segment's first step is already back at its start
        let (mut arrived, mut starts): (Vec<Stop>, Vec<(String, Mach)>) = (Vec::new(), Vec::new());
        for t in ends.stops {
            match t.m.pc == at && t.m.calls.is_empty() {
                true => arrived.push(t),
                false => starts.push((t.guard, t.m)),
            }
        }
        starts.extend(ends.cuts.into_iter().map(|t| (t.guard, t.m)));
        for (g, n) in ends.notes {
            let s = made
                .noted
                .get(n)
                .and_then(|i| made.summaries.get(*i))
                .ok_or_else(|| BackendError::Mismatch(format!("note {n} has no summary")))?;
            starts.push((g, s.entry.clone()));
        }
        let mut spans = BTreeMap::new();
        for (start, sp) in self.spans {
            // the structural check lays spans end to end: one ends at each index
            if spans.insert(sp.end, (*start, sp)).is_some() {
                return Err(BackendError::Mismatch(format!(
                    "two spans end at {}",
                    sp.end
                )));
            }
        }
        let mut hook = Back {
            cuts: &cuts,
            spans: &spans,
            landings: self.landings,
            place: Place {
                homes: &self.rel.homes,
                frame: self.frame,
                cond: self.cond,
            },
            known,
            exits: &exits,
            summaries: &made.summaries,
            obligations: Vec::new(),
        };
        let back = pisa::run_hooked(w, self.img, Dir::Backward, starts, &mut hook)
            .map_err(BackendError::Pisa)?;
        arrived.extend(back.cuts.into_iter().filter(|c| c.m.pc == at));
        let mut claims = hook.obligations;
        claims.push(match arrived.is_empty() {
            true => "false".to_string(),
            false => {
                let m = merged(w, &arrived.iter().collect::<Vec<_>>());
                self.rel.related(self.img.mem, &m, words, start)
            }
        });
        Ok(claims)
    }
}

/// The hook of a backward segment run.
struct Back<'a> {
    /// The indices where a path stops (outside calls).
    cuts: &'a BTreeSet<u32>,
    /// The statement spans the structural check covers, by their end:
    /// each undone as its effect ([`crate::sim_call::effect`]).
    spans: &'a BTreeMap<u32, (u32, &'a Span)>,
    /// The branch pairs' landing paths by their end, run backward as
    /// their flow lemmas say ([`landings`]).
    landings: &'a Jumps,
    /// Where the spans run.
    place: Place<'a>,
    /// The forward spans' updates, so that undoing one folds back.
    known: Known,
    /// Each code by the index of its return `SWAPBR`.
    exits: &'a BTreeMap<u32, Callee>,
    /// The calls the forward run replaced.
    summaries: &'a [Summary],
    /// What each undone call must meet (each `guard ⇒ the forward exit`).
    obligations: Vec<String>,
}

impl Hook for Back<'_> {
    fn at(&mut self, w: &mut Words, guard: &str, m: &Mach, fresh: bool) -> Result<At, PisaError> {
        // `m` is at the next index to undo: the path's own PC is past it
        let pc = m.pc.wrapping_add(if m.br == 0 { 1 } else { m.br });
        if m.calls.is_empty() {
            if !fresh && self.cuts.contains(&pc) {
                return Ok(At::Cut);
            }
            if let Some(r) = self.landings.get(&pc).and_then(|j| jumped(m, j)) {
                return Ok(At::Replace(r));
            }
            // `effect` needs BR 0 (`Place::clean`)
            let undone = match self.spans.get(&pc) {
                Some(sp) => effect(w, &mut self.known, self.place, m, *sp, Dir::Backward),
                None => None,
            };
            return Ok(match undone {
                Some(r) => At::Replace(vec![(Cond::K(true), r)]),
                None => At::Step,
            });
        }
        if fresh {
            return Ok(At::Step);
        }
        if m.br != 0 || !self.exits.contains_key(&pc) {
            return Ok(At::Step);
        }
        let site = m.calls.last().copied().unwrap_or(0);
        let mut made = self
            .summaries
            .iter()
            .filter(|s| s.site == site && s.exit.pc == pc);
        let s = match (made.next(), made.next()) {
            (Some(s), None) => s,
            // a path the forward run cannot take: it arrives nowhere
            (None, _) => return Ok(At::Replace(vec![(Cond::K(true), Replaced::Note(0))])),
            (Some(_), Some(_)) => {
                return Err(PisaError::Unsupported {
                    at: pc,
                    what: format!("a call from index {site} that the forward run made twice"),
                });
            }
        };
        let mut here = m.clone();
        here.pc = pc;
        self.obligations
            .push(app("=>", &[guard, &same(&here, &s.exit)]));
        Ok(At::Replace(vec![(
            Cond::K(true),
            Replaced::Run(s.entry.clone()),
        )]))
    }
}

/// A `Bool`: machines `a` and `b` are the same (PC, BR, calls in
/// progress, every register, data word and stack word).
fn same(a: &Mach, b: &Mach) -> String {
    let mut out = vec![(a.pc == b.pc && a.br == b.br && a.calls == b.calls).to_string()];
    out.extend((1..32).map(|r| eq(&a.reg(r).term(), &b.reg(r).term())));
    let keys: BTreeSet<u32> = a.mem.keys().chain(b.mem.keys()).copied().collect();
    out.extend(
        keys.iter()
            .map(|k| eq(&a.word(*k).term(), &b.word(*k).term())),
    );
    match (&a.stack, &b.stack) {
        (None, None) => {}
        (Some(x), Some(y)) => {
            out.push(((&x.base, x.reg, x.frame) == (&y.base, y.reg, y.frame)).to_string());
            let at = |s: &crate::pisa::Stack, k: &u32| {
                s.words
                    .get(k)
                    .map_or_else(|| crate::smtlib::lit(32, 0), |v| v.term())
            };
            let keys: BTreeSet<u32> = x.words.keys().chain(y.words.keys()).copied().collect();
            out.extend(keys.iter().map(|k| eq(&at(x, k), &at(y, k))));
        }
        _ => out.push("false".to_string()),
    }
    and(&out)
}

#[cfg(test)]
#[path = "sim_back_guards.rs"]
mod guards;
