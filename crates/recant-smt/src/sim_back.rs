//! The backward claim of a segment of a backend simulation certificate
//! ([`crate::sim_backend::backend_back`]): the PISA-T run backward from
//! wherever the forward segment of a block ends gives back the machine the
//! segment started from.
//!
//! The backward starts are every end of the forward segment: the paths
//! that reached a cut point, the paths that stopped (a stop leaves the
//! machine as before its step; a stop that a span run as its effect made
//! past its first word starts from the span's start, which the backward
//! run of the words before the stop gives back by R-STEP: they ran
//! forward without a stop, and none is a horizon), and the calls whose callee stopped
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
//! **Spans undone without a lemma of their own (#231).** At a span's end
//! with BR 0 (a path in flight undoes the word at PC − BR next, so it is
//! at no span's end), with the machine `E` as the span's start needs
//! ([`crate::sim_effect::effect`]; where its terms do not show it, under
//! the `Bool` that `E` meets it, the words then 0, and else the path
//! arrives nowhere, #375), the hook puts the path at the span's start with
//! `M`, the effect undone:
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
//! **Branch pairs backward, by the same argument (#231, #233).** At the
//! end of a branch pair's path (a landing, or a come-from's `TCome` stop),
//! the hook puts the path at the path's start by the path's forward flow
//! lemma and R-STEP; [`crate::sim_jumps`] states the argument.
//!
//! **The call code's transfers and link `EXCH`s backward (#418)**, by
//! their lemmas and R-STEP too ([`crate::sim_transfer`]). Every word runs
//! by a lemma or an effect in the programs checked (`fallbacks`).

use crate::backend_cert::BackendError;
use crate::backend_struct::Span;
use crate::pisa::{self, Mach, PisaError, Stop};
use crate::pisa_hook::{At, Ends, Hook, Replaced};
use crate::pisa_merge::merged;
use crate::pisa_word::{Cond, Words};
use crate::rmir_word::Known;
use crate::sim_backend::Query;
use crate::sim_call::{Callee, Made, Summary};
use crate::sim_effect::{NOWHERE, Place, effect_owned};
use crate::sim_jumps::{Landings, undone};
use crate::sim_relation::Frame;
use crate::sim_state::CutState;
use crate::smtlib::{and, app, eq};
use recant_mir::ir::Dir;
use std::collections::{BTreeMap, BTreeSet};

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
        (words, start, state): (&[String], &Frame, &CutState),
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
        for mut t in ends.stops {
            // a stop a span's effect made inside it: from its start (R-STEP)
            if let Some((_, base)) = made.inside.iter().find(|(x, _)| *x == t.m) {
                t.m = base.clone();
            }
            match t.m.pc == at && t.m.br == 0 && t.m.calls.is_empty() {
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
        let mut hook = Back {
            cuts: &cuts,
            spans: &self.ends,
            landings: self.landings,
            parks: self.parks,
            place: Place {
                homes: &self.rel.homes,
                reg_mask: self.rel.reg_mask,
                word_vars: &self.rel.word_vars,
                frame: self.frame,
                cond: self.layout.cond().bits(),
                flags: self.msize.is_some(),
                stops: false,
            },
            known,
            exits: &exits,
            summaries: &made.summaries,
            obligations: Vec::new(),
            burns: &self.burns,
            fell_back: 0,
            paths_run: 0,
            links: self.links,
            links_run: 0,
            transfers: self.transfers,
            transfers_run: 0,
            exchs_run: 0,
            mem: self.img.mem,
        };
        // with a threaded pair (#791) a backward path can reach another
        // forward end at a block start (the pair's join falls in from
        // one): there each such start runs alone, so no path that reaches
        // it is merged into it before it steps (and cut there with it)
        let groups = match code.threaded.is_empty() {
            true => vec![starts],
            false => {
                let at_cut = |m: &Mach| m.br == 0 && m.calls.is_empty() && cuts.contains(&m.pc);
                let (alone, rest): (Vec<_>, Vec<_>) =
                    starts.into_iter().partition(|s| at_cut(&s.1));
                let rest = Some(rest).filter(|r| !r.is_empty());
                alone.into_iter().map(|s| vec![s]).chain(rest).collect()
            }
        };
        let mut back = crate::pisa_hook::Ends::default();
        for g in groups {
            let e = pisa::run_hooked_ranked(w, self.img, &self.ranks, Dir::Backward, g, &mut hook)
                .map_err(BackendError::Pisa)?;
            back.stops.extend(e.stops);
            back.cuts.extend(e.cuts);
            back.notes.extend(e.notes);
        }
        let ran = [
            hook.fell_back,
            hook.paths_run,
            hook.links_run,
            hook.transfers_run,
            hook.exchs_run,
        ];
        self.fell_back.set(self.fell_back.get().with(&ran));
        arrived.extend(back.cuts.into_iter().filter(|c| c.m.pc == at));
        let mut claims = hook.obligations;
        let back_at = match arrived.is_empty() {
            true => "false".to_string(),
            false => {
                let m = merged(w, &arrived.iter().collect::<Vec<_>>());
                let r = self.rel.related(self.img.mem, &m, words, start);
                match state {
                    None => r,
                    Some((parks, mem)) => {
                        let mut all = vec![r];
                        all.extend(self.cut_state(&m, parks, mem));
                        and(&all)
                    }
                }
            }
        };
        // with flags and memory: or a backward step onto a `BURN` (the
        // forward run burned), here or in a callee that may burn
        let horizons = back
            .stops
            .iter()
            // only at a `burn` statement's own `BURN` (the forward run burned)
            .filter(|t| t.why == crate::pisa::Why::THorizon)
            .filter(|t| self.burn_at.contains(&t.m.next(Dir::Backward)))
            .map(|t| t.guard.clone())
            .chain(
                back.notes
                    .iter()
                    .filter(|(_, n)| *n == HORIZON)
                    .map(|(g, _)| g.clone()),
            );
        claims.push(match state {
            None => back_at,
            Some(_) => {
                let mut either: Vec<String> = horizons.collect();
                either.push(back_at);
                crate::smtlib::or(&either)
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
    /// The branch pairs' paths by their end (PC and BR), run backward as
    /// their flow lemmas say ([`crate::sim_jumps::landings`]).
    landings: &'a Landings,
    /// The parked stops of the pairs on a home register by path end
    /// ([`crate::backend_flow_park`]).
    parks: &'a crate::backend_flow_park::Parks,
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
    /// The return `SWAPBR` of each code whose run may burn.
    burns: &'a BTreeSet<u32>,
    /// The span ends reached whose span was not undone as its effect.
    fell_back: usize,
    /// The branch pairs' path ends reached whose path was not undone as
    /// its lemma says: its words ran (#386).
    paths_run: usize,
    /// The call code's stretches ([`crate::sim_links`]).
    links: &'a crate::sim_links::Links,
    /// The stretch ends reached, BR 0, whose stretch was not undone as its
    /// lemma says: its words ran (#396).
    links_run: usize,
    /// The call code's transfers ([`crate::sim_transfer`]).
    transfers: &'a crate::sim_transfer::Transfers,
    /// The transfer ends reached, BR 0, whose transfer was not undone as
    /// its lemma says: its words ran (#418).
    transfers_run: usize,
    /// The link `EXCH`s undone, BR 0, not as their lemma says: by the
    /// encoding (#418).
    exchs_run: usize,
    /// The data memory's size.
    mem: usize,
}

impl Back<'_> {
    /// A call's transfer undone at `m` (its own PC `pc`) as its lemma and
    /// R-STEP say ([`crate::sim_transfer`]); its words run where it is not
    /// (counted).
    fn transfer(&mut self, m: &Mach, pc: u32) -> Option<Vec<(Cond, Replaced)>> {
        use crate::sim_transfer::Taken;
        match self.transfers.exch(m, true, self.mem) {
            Taken::Ran(r) => return Some(r),
            Taken::Words => self.exchs_run += 1,
            Taken::No => {}
        }
        match self.transfers.undone(m, pc) {
            Taken::Ran(r) => Some(r),
            Taken::Words => {
                self.transfers_run += 1;
                None
            }
            Taken::No => None,
        }
    }
}

/// The note of an undone call whose callee may burn: its backward run may
/// stop with `THorizon` (its own `backend-back-sim` claim allows it).
const HORIZON: usize = 1;

/// The return `SWAPBR` of each code of `rel` whose run may burn: its own
/// R-MIR burns, or a code it calls does.
pub(crate) fn burning(rel: &crate::sim_relation::Relation) -> BTreeSet<u32> {
    use recant_mir::ir::{FlagOp, Instr};
    let body = |c: &crate::sim_relation::Code| {
        c.proc
            .blocks
            .iter()
            .flat_map(|b| b.body.clone())
            .collect::<Vec<_>>()
    };
    let mut burns: BTreeSet<usize> = (0..rel.codes.len())
        .filter(|i| {
            body(&rel.codes[*i]).iter().any(|x| {
                matches!(
                    x,
                    Instr::Flag {
                        op: FlagOp::Burn,
                        ..
                    }
                )
            })
        })
        .collect();
    loop {
        let more: Vec<usize> = (0..rel.codes.len())
            .filter(|i| !burns.contains(i))
            .filter(|i| {
                body(&rel.codes[*i]).iter().any(|x| match x {
                    Instr::Call { dir, proc, .. } => rel.codes.iter().enumerate().any(|(j, c)| {
                        burns.contains(&j) && c.target == recant_backend::Target::Proc(*proc, *dir)
                    }),
                    _ => false,
                })
            })
            .collect();
        if more.is_empty() {
            break;
        }
        burns.extend(more);
    }
    burns
        .iter()
        .filter(|i| rel.codes[**i].entry.is_some())
        .map(|i| rel.codes[*i].exit)
        .collect()
}

impl Hook for Back<'_> {
    fn at(&mut self, w: &mut Words, guard: &str, m: &Mach, fresh: bool) -> Result<At, PisaError> {
        self.at_owned(w, guard, m.clone(), fresh).map(|(a, _)| a)
    }

    fn at_owned(
        &mut self,
        w: &mut Words,
        guard: &str,
        m: Mach,
        fresh: bool,
    ) -> Result<(At, Option<Mach>), PisaError> {
        // `m` is at the next index to undo: the path's own PC is past it
        let pc = m.pc.wrapping_add(if m.br == 0 { 1 } else { m.br });
        if m.calls.is_empty() {
            if !fresh && m.br == 0 && self.cuts.contains(&pc) {
                return Ok((At::Cut, Some(m)));
            }
            if let Some(r) = self.transfer(&m, pc) {
                return Ok((At::Replace(r), Some(m)));
            }
            if let Some(r) = self.parks.pairs.undone(pc, &m) {
                return Ok((At::Replace(r), Some(m)));
            }
            if let Some(r) = undone(self.landings, pc, &m, self.parks.back.get(&(pc, m.br))) {
                return Ok((At::Replace(r), Some(m)));
            }
            if self.landings.contains_key(&(pc, m.br)) {
                self.paths_run += 1;
            }
            if let Some(st) = self.links.to.get(&pc) {
                match crate::sim_links::undone(w, &m, st) {
                    Some(r) => return Ok((At::Replace(r), Some(m))),
                    None if m.br == 0 => self.links_run += 1,
                    None => {}
                }
            }
            // a path in flight (BR not 0) undoes the word at PC − BR next,
            // not the span's last word: it is at no span's end
            let span = self.spans.get(&pc).filter(|_| m.br == 0).copied();
            let (undone, orig) = match span {
                Some(sp) => effect_owned(w, &mut self.known, self.place, m, sp, Dir::Backward),
                None => (None, Some(m)),
            };
            if undone.is_none() && span.is_some() {
                self.fell_back += 1;
            }
            return Ok(match undone {
                Some(r) => (At::Replace(r), orig),
                None => (At::Step, orig),
            });
        }
        if let Some(r) = self.transfer(&m, pc) {
            return Ok((At::Replace(r), Some(m)));
        }
        if fresh {
            return Ok((At::Step, Some(m)));
        }
        if m.br != 0 || !self.exits.contains_key(&pc) {
            return Ok((At::Step, Some(m)));
        }
        let site = m.calls.last().copied().unwrap_or(0);
        let mut made = self
            .summaries
            .iter()
            .filter(|s| s.site == site && s.exit.pc == pc);
        let s = match (made.next(), made.next()) {
            (Some(s), None) => s,
            // a path the forward run cannot take: it arrives nowhere
            (None, _) => {
                return Ok((
                    At::Replace(vec![(Cond::K(true), Replaced::Note(NOWHERE))]),
                    Some(m),
                ));
            }
            (Some(_), Some(_)) => {
                return Err(PisaError::Unsupported {
                    at: pc,
                    what: format!("a call from index {site} that the forward run made twice"),
                });
            }
        };
        let mut here = m;
        here.pc = pc;
        self.obligations
            .push(app("=>", &[guard, &same(&here, &s.exit)]));
        let run = Replaced::Run(s.entry.clone());
        if self.burns.contains(&pc) {
            let h = w.s.declare(
                &format!("horizon{}", self.obligations.len()),
                crate::smtlib::Sort::Bool,
            );
            return Ok((
                At::Replace(vec![
                    (Cond::S(h.clone()), Replaced::Note(HORIZON)),
                    (Cond::S(crate::smtlib::not(&h)), run),
                ]),
                None,
            ));
        }
        Ok((At::Replace(vec![(Cond::K(true), run)]), None))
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
    // the flags and the program's memory, where they may differ
    out.extend(
        a.park
            .iter()
            .zip(&b.park)
            .filter(|(x, y)| x != y)
            .map(|(x, y)| eq(x, y)),
    );
    match (&a.data, &b.data) {
        (Some(x), Some(y)) if x.array != y.array => out.push(eq(&x.array, &y.array)),
        (Some(_), None) | (None, Some(_)) => out.push("false".to_string()),
        _ => {}
    }
    match (&a.stack, &b.stack) {
        (None, None) => {}
        (Some(x), Some(y)) => {
            out.push(((&x.base, x.reg, x.frame) == (&y.base, y.reg, y.frame)).to_string());
            let at = |s: &crate::pisa_stack::Stack, k: &u32| {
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
