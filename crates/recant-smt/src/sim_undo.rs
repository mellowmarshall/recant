//! The backward form's own effects and lemmas (#427): in `backend-sim
//! backward` ([`crate::sim_inverse`]), the hook ([`crate::sim_call::Segment`]
//! with `Dir::Backward`) undoes each statement's span as its effect, and
//! each branch pair's path, call code stretch, call transfer and link
//! `EXCH` as its lemma says, as `backend-back-sim` does ([`crate::sim_back`]),
//! with one change: where the end does not meet what the lemma needs, the
//! words run by the encoding ([`Replaced::Words`]), not `NOWHERE`.
//!
//! **The argument, from any machine.** A backward segment starts from a
//! machine related to the R-MIR state at a body end, not from one a
//! forward run reached. R-STEP needs no such run. Let `E` be the machine
//! at a span's (a path's, a stretch's, a transfer's) end, and `G` the
//! `Bool` under which the hook takes it, with `S` the machine it puts at
//! the start. The hook's checks are on `E` alone, and they give:
//! 1. **`S` meets the lemma's premise under `G`.** For a span:
//!    [`crate::sim_effect`]'s backward guard, which is `E`'s BR 0, its
//!    temporaries and non-home frame words 0 and non-home flags live (`S`
//!    keeps them), no home register the code names parked **in `S`**
//!    (each flag on `S`, not on `E`: an undone wake's own register is
//!    parked in `S`, so an operand check that names it makes `G` false
//!    and the words run, #427's review; a flag instance's own register is
//!    otherwise checked by the instance's terms), an undone park's or
//!    wake's flag on `E`, a zero `PARKZ`/`WAKEZ` word and a guarded
//!    address below `msize` (the effect changes neither). For a path: BR 0
//!    at `S` and the condition register as the path's case
//!    ([`crate::sim_jumps::undone`]). For a stretch or a transfer: BR 0,
//!    the link literal in r31 and the live literal flag. These are the
//!    lemmas' premises: the rule lemmas with park flags composed by the
//!    structural check (a span), the flow lemmas with park flags (a
//!    path), the stretch and transfer lemmas (#396, #418).
//! 2. **The lemma takes `S` to `E`.** `S` is `E` with the effect undone:
//!    `undoing` undoes the encoding's update (the `folds` test), a swap
//!    and an exclusive or undo themselves, an exchange is stored back,
//!    and a path, stretch or transfer moves only the PC and BR (a
//!    stretch: its register by `(±x) - add`). So the forward run from `S`
//!    reaches `E`, every step running.
//! 3. **No step of it is a horizon** (the encoder refuses `IN_EXCH` and
//!    `OUT_COMMIT`; a `burn`'s span is not undone past its `BURN w`).
//! 4. **R-STEP** (`fwd_then_bwd`, spec/isa/LAWS.bend, for every machine):
//!    the backward step is a function, so by induction over the forward
//!    run `S = M0, ..., Mn = E`, the backward run from `E` reaches `S`.
//!
//! The direction is from `S` (which the hook makes from `E`) forward to
//! `E`, never from `E`'s past: so the argument holds of a related machine.
//! What R-STEP does not give is where the backward run from `E` stops
//! when `G` is false: R-STEP covers runs, not stops. So under `not G` the
//! words run by the encoding. `backend-back-sim` makes that case
//! `NOWHERE` (a path a forward run cannot take); a related machine can
//! take it (a parked variable, an address past `msize`), so here it must
//! run. Two one-word outcomes need no R-STEP: a `burn`'s span stops with
//! `THorizon` at its `BURN w` under `G` (law `horizon_bwd`: a backward
//! step onto a horizon stops, from any machine), and a link `EXCH`'s
//! backward `TMem` is the encoding's own stop of that word
//! ([`crate::sim_transfer`]). A path end whose cases do not cover every
//! machine (`backend-back-sim` lets the rest arrive nowhere) has the rest
//! stop with `TCome` at the pair's `BNZ`, as the pair's backward stop
//! lemma says ([`crate::backend_flow_back`], #444, proved on the
//! encoding's backward steps); where no lemma states it, the rest runs by
//! the encoding.
//!
//! **What it costs the claim.** Nothing it states changes: each outcome is
//! a machine the real backward run reaches, and the rest runs as before.

use crate::pisa::Mach;
use crate::pisa_hook::Replaced;
use crate::pisa_word::{Cond, Words};
use crate::sim_call::Segment;
use crate::sim_effect::{NOWHERE, effect_owned};
use crate::sim_stops::UNREACHED;
use crate::smtlib::{and, not, or};

impl Segment<'_> {
    /// Backward, at `m` whose own PC is `pc` (past the index it undoes
    /// next): the call code's transfer or link `EXCH`, or (outside calls)
    /// a branch pair's path, a stretch or a span undone as its lemma or
    /// effect says (module doc); `None` where the words run (counted).
    pub(crate) fn undone_owned(
        &mut self,
        w: &mut Words,
        guard: &str,
        m: Mach,
        pc: u32,
    ) -> (Option<Vec<(Cond, Replaced)>>, Option<Mach>) {
        use crate::sim_transfer::Taken;
        match self.transfers.exch(&m, true, self.mem) {
            Taken::Ran(r) => return (Some(self.taken(r)), Some(m)),
            Taken::Words => self.exchs_run += 1,
            Taken::No => {}
        }
        match self.transfers.undone(&m, pc) {
            Taken::Ran(r) => return (Some(self.taken(r)), Some(m)),
            Taken::Words => self.transfers_run += 1,
            Taken::No => {}
        }
        if !m.calls.is_empty() {
            return (None, Some(m));
        }
        // a threaded pair's cases cover every machine (#791)
        if let Some(r) = self.parks.pairs.undone(pc, &m) {
            return (Some(self.taken(r)), Some(m));
        }
        let park = self.parks.back.get(&(pc, m.br));
        if let Some(r) = crate::sim_jumps::undone(self.landings, pc, &m, park) {
            // cases that cover every machine need no words; else the case
            // no path ends with stops as its lemma says (#444)
            if crate::sim_jumps::covers(self.landings, pc, &m) {
                return (Some(self.taken(r)), Some(m));
            }
            let at = (pc, park.is_some());
            let stop = crate::sim_jumps::stopped(self.back_stops, self.landings, at, &m);
            let out = match stop {
                Some(s) => {
                    self.stopped += 1;
                    let mut r: Vec<(Cond, Replaced)> =
                        r.into_iter().map(|(c, x)| (konst(c), x)).collect();
                    r.push((konst(s.0), s.1));
                    r.retain(|(c, _)| *c != Cond::K(false));
                    r
                }
                None => self.covered(r),
            };
            return (Some(out), Some(m));
        }
        if self.landings.contains_key(&(pc, m.br)) {
            self.paths_run += 1;
        }
        if let Some(st) = self.links.to.get(&pc) {
            match crate::sim_links::undone(w, &m, st) {
                Some(r) => return (Some(self.taken(r)), Some(m)),
                None if m.br == 0 => self.links_run += 1,
                None => {}
            }
        }
        // a path in flight (BR not 0) is at no span's end
        let Some(&span) = self.ends.get(&pc).filter(|_| m.br == 0) else {
            return (None, Some(m));
        };
        let place = crate::sim_effect::Place {
            homes: self.homes,
            reg_mask: self.reg_mask,
            word_vars: self.word_vars,
            frame: self.frame,
            cond: self.cond,
            flags: self.msize.is_some(),
            stops: true,
        };
        let (r, orig) = effect_owned(
            w,
            &mut self.known,
            place,
            m,
            span,
            recant_mir::ir::Dir::Backward,
        );
        let Some(r) = r else {
            self.fell_back += 1;
            return (None, orig);
        };
        // no case is undone as the effect: the words run (counted)
        if let [(Cond::K(true), Replaced::Note(NOWHERE))] = r.as_slice() {
            self.fell_back += 1;
            return (None, orig);
        }
        // the backward stops by lemma (#433): the case no machine takes is
        // the certificate's claim, and the cases cover every machine
        let nowhere = r.iter().any(|(_, x)| matches!(x, Replaced::Note(NOWHERE)));
        if span.1.stops.back.is_some() && !nowhere {
            let mut out = Vec::new();
            for (c, x) in r {
                match (c, x) {
                    (Cond::S(t), Replaced::Note(UNREACHED)) => {
                        let left = and(&[guard.to_string(), t]);
                        self.made.obligations.push(not(&left));
                    }
                    (Cond::K(false), _) => {}
                    (c, x) => out.push((konst(c), x)),
                }
            }
            let every = out.iter().any(|(c, _)| *c == Cond::K(true));
            match out.iter().any(|(_, x)| matches!(x, Replaced::Words)) {
                true => self.guarded += 1,
                false if every => self.taken += 1,
                false => self.stopped += 1,
            }
            return (Some(out), orig);
        }
        // what a forward run cannot reach, a related machine can: there
        // the words run
        let r: Vec<_> = r
            .into_iter()
            .map(|(c, x)| match x {
                Replaced::Note(NOWHERE) => (c, Replaced::Words),
                x => (c, x),
            })
            .collect();
        (Some(self.covered(r)), orig)
    }

    /// `r`, with the words run where no case of it holds (a path end's
    /// cases need not cover every machine), counted: taken where one case
    /// holds of every machine, else taken under a guard.
    fn covered(&mut self, r: Vec<(Cond, Replaced)>) -> Vec<(Cond, Replaced)> {
        let r: Vec<(Cond, Replaced)> = r
            .into_iter()
            .map(|(c, x)| (konst(c), x))
            .filter(|(c, _)| *c != Cond::K(false))
            .collect();
        let words = r.iter().any(|(_, x)| matches!(x, Replaced::Words));
        if r.iter().any(|(c, _)| *c == Cond::K(true)) && !words {
            return self.taken(r);
        }
        self.guarded += 1;
        match words {
            true => r,
            false => {
                let cases: Vec<String> = r
                    .iter()
                    .filter_map(|(c, _)| match c {
                        Cond::S(t) => Some(t.clone()),
                        Cond::K(_) => None,
                    })
                    .collect();
                let mut r = r;
                r.push((Cond::S(not(&or(&cases))), Replaced::Words));
                r
            }
        }
    }
}

impl Segment<'_> {
    /// `r`, counted as taken from every machine.
    fn taken(&mut self, r: Vec<(Cond, Replaced)>) -> Vec<(Cond, Replaced)> {
        self.taken += 1;
        r
    }
}

/// `c`, a `Bool` that is `true` or `false` as text made a constant.
fn konst(c: Cond) -> Cond {
    match c {
        Cond::S(t) if t == "true" || t == "(not false)" => Cond::K(true),
        Cond::S(t) if t == "false" || t == "(not true)" => Cond::K(false),
        c => c,
    }
}
