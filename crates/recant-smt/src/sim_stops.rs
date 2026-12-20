//! The backward stops by lemma (#433): in the backward form
//! ([`crate::sim_undo`]), where a span's guard `G` is false, the backward
//! run of its words stops as the structural check's backward stop
//! discipline says ([`crate::backend_struct::Back`]), not by the encoding.
//!
//! **The argument**, from the end `E` (BR 0, the temporaries and the
//! other frame words 0, the other flags live: `need`). The stops are in
//! backward run order; the `k`th holds under its condition `c_k` and no
//! earlier one's, each on `E`'s flags (no flag changes before the memory
//! or flag instance is undone, and the discipline takes no check past it):
//! 1. Under `not c_1 .. not c_{k-1}`, every register that a later
//!    instance names is live, so each later instance is undone by its
//!    lemma and R-STEP (a run, not a stop), and the backward run reaches
//!    the `k`th place's instance end. There the machine is `E` on r30,
//!    r31, every flag and data word, with the instance's temporaries 0
//!    and live, and on every home but those a later instance wrote: those
//!    hold their words at that end in the structural check's term trace
//!    (`Back::Park`'s moved homes, #444), evaluated on the start `S` the
//!    hook made of `E` (the trace's terms are over the step's start).
//! 2. From that machine, the instance's backward stop lemma (proved on
//!    the encoding's backward steps, not by R-STEP): a word instance's
//!    `TPark` at its backward check line when a register it names there
//!    is parked ([`crate::backend_rules::parked_back_lemma`]); the memory
//!    or flag instance's backward stops ([`crate::backend_rules_mem`]):
//!    an access's `TPark` at its last `SLTUX` (address register parked),
//!    `TPark` or `TMem` at its backward trap stub (address at or past
//!    `msize`), `TPark` at the access (`d` parked); an unguarded one's
//!    `TPark` at its word; an undone park's `TPark` for a flag that is not
//!    the park's and `TNull` for a nonzero `PARKZ` word; an undone wake's
//!    `TPark` for a parked `d` and `TNull` for a nonzero `WAKEZ` word; a
//!    burn's `THorizon` at its `BURN w`, from any machine.
//!
//! So the stop's machine is `E` with the moved homes, but the temporaries
//! and the unused registers that are neither homes nor cached pool registers
//! (the condition register among them), its PC at the stop: cached pool
//! registers stay equal to `E`'s (checked by `backend_struct_back`'s `same`
//! clause on memory/flag instances and `moved` on word instances, #676), and
//! the state at a stop never reads `cond` or a zero temporary (pruned by
//! `at_stop`), as forward ([`crate::sim_effect`]).
//!
//! What is left, `need` and no `c_k` and not `G`, is a case that no
//! machine takes when the discipline and the guard agree: the hook makes
//! it a claim of the certificate (its path guard and it are false), not
//! an outcome. Where `need` is false, the words run by the encoding.

use crate::backend_struct::{Back, Effect, Moved, Span};
use crate::machine;
use crate::pisa::{Mach, Why};
use crate::pisa_hook::Replaced;
use crate::pisa_word::Cond;
use crate::smtlib::{and, app, eq, lit, not};
use recant_mir::ir::FlagOp;

/// The machine at a stop with moved homes: the end's, with those homes'
/// words there (#444).
pub(crate) type MovedAt<'a> = &'a dyn Fn(&Moved) -> Option<Mach>;

/// The note of the case no machine takes ([`stopped`]): the hook makes it
/// a claim, never an outcome.
pub(crate) const UNREACHED: usize = usize::MAX;

/// The backward outcomes of span `sp` from `m` at its end (module doc),
/// with the backward stops `back`: `run` under `ok` (the guard `G`, `need`
/// in it), each stop under `need`, the case left as [`UNREACHED`], and
/// the words where `need` is false. `access` is an access's address and
/// `msize`, `word` a variable's word at `m`.
pub(crate) fn stopped(
    m: &Mach,
    (sp, back): (&Span, &[Back]),
    (access, moved_at): (&Option<(String, u32)>, MovedAt),
    word: impl Fn(&usize) -> String,
    (need, ok, run): (Vec<String>, String, Option<Replaced>),
) -> Vec<(Cond, Replaced)> {
    let parked = |r: u32| machine::parked(&m.park[r as usize]);
    let mut list: Vec<(String, Why, u32)> = Vec::new();
    // a word instance's stop machine where a later instance wrote a home
    // (#444), by the index of its line
    let mut machines: Vec<(u32, Mach)> = Vec::new();
    for b in back {
        match (b, sp.stops.inst.as_ref()) {
            (Back::Park(at, regs, moved), _) => {
                let ps: Vec<String> = regs.iter().map(|r| parked(*r)).collect();
                list.push((machine::any(&ps), Why::TPark, *at));
                if !moved.is_empty() {
                    let Some(here) = moved_at(moved) else {
                        return words(ok, run);
                    };
                    machines.push((*at, here));
                }
            }
            (Back::Inst(g), Some(i)) => {
                let (pd, pa, at) = (parked(i.d), parked(i.a), i.at);
                match (&sp.effect, access, g, i.guard) {
                    (Effect::Access(..), _, None, _) => {
                        list.push((machine::any(&[pd, pa]), Why::TPark, at));
                    }
                    (
                        Effect::Access(..),
                        Some((a, size)),
                        Some((check, stub)),
                        Some((_, _, acc)),
                    ) => {
                        let out = not(&app("bvult", &[a, &lit(32, u64::from(*size))]));
                        list.push((pa, Why::TPark, at + check));
                        list.push((and(&[out.clone(), pd.clone()]), Why::TPark, at + stub));
                        list.push((out, Why::TMem, at + stub));
                        list.push((pd, Why::TPark, at + acc));
                    }
                    (Effect::Flag(op, k), _, _, _) => {
                        let f = &m.park[i.d as usize];
                        let nonzero = not(&eq(&word(k), &lit(32, 0)));
                        let (wrong, z) = match op {
                            FlagOp::Park { z } => {
                                (machine::not_flag(f, &machine::flag(Some(*z))), *z)
                            }
                            FlagOp::Wake { z } => (pd, *z),
                            FlagOp::InExch
                            | FlagOp::InEnd
                            | FlagOp::OutCommit
                            | FlagOp::UnInExch
                            | FlagOp::UnInEnd
                            | FlagOp::UnOutCommit => {
                                return vec![(Cond::K(true), Replaced::Note(UNREACHED))];
                            }
                            FlagOp::Burn | FlagOp::Unburn => {
                                list.push(("true".to_string(), Why::THorizon, at + 1));
                                continue;
                            }
                        };
                        list.push((wrong, Why::TPark, at));
                        if z {
                            list.push((nonzero, Why::TNull, at));
                        }
                    }
                    // no stop the discipline states: the words run
                    _ => return words(ok, run),
                }
            }
            (Back::Inst(_), None) => return words(ok, run),
        }
    }
    let mut outs = Vec::new();
    if let Some(run) = run {
        outs.push((Cond::S(ok.clone()), run));
    }
    let (mut pass, mut every) = (need.clone(), false);
    for (c, why, at) in list {
        if c == "false" {
            continue;
        }
        let mut here = machines
            .iter()
            .find(|(i, _)| *i == at && why == Why::TPark)
            .map_or_else(|| m.clone(), |(_, x)| x.clone());
        here.pc = at + 1;
        let mut g = pass.clone();
        g.push(c.clone());
        outs.push((Cond::S(and(&g)), Replaced::Stop(why, here)));
        // a burn's `BURN w` takes every machine left
        if c == "true" {
            every = true;
            break;
        }
        pass.push(not(&c));
    }
    if !every {
        pass.push(not(&ok));
        outs.push((Cond::S(and(&pass)), Replaced::Note(UNREACHED)));
    }
    if !need.is_empty() {
        outs.push((Cond::S(not(&and(&need))), Replaced::Words));
    }
    outs
}

/// `run` under `ok`, and the words elsewhere.
fn words(ok: String, run: Option<Replaced>) -> Vec<(Cond, Replaced)> {
    let mut outs = Vec::new();
    if let Some(run) = run {
        outs.push((Cond::S(ok.clone()), run));
    }
    outs.push((Cond::S(not(&ok)), Replaced::Words));
    outs
}

#[cfg(test)]
mod tests {
    use super::{UNREACHED, stopped};
    use crate::backend_struct::{Back, Effect, Span, Stops};
    use crate::pisa::Mach;
    use crate::pisa_hook::Replaced;
    use crate::pisa_word::{Cond, Val};
    use crate::smtlib::not;

    /// A span whose discipline states a stop for r1 but whose guard reads
    /// r2 too (they disagree): the case left, `not c` and `not G`, is
    /// [`UNREACHED`] (the hook makes it a claim), never dropped. Light: no
    /// solver, well under 0.1 s.
    #[test]
    fn the_case_left_is_unreached_not_dropped() {
        let mut m = Mach::new(4, vec![Val::C(0); 32]);
        m.park[1] = "f1".to_string();
        let sp = Span {
            end: 4,
            effect: Effect::Swap(0, 1),
            stops: Stops {
                named: vec![1, 2],
                back: Some(vec![Back::Park(3, vec![1], Vec::new())]),
                ..Stops::default()
            },
            in_cache: Default::default(),
            out_cache: Default::default(),
            zero_in: Vec::new(),
            zero_out: Vec::new(),
            below: None,
            below_expr: None,
        };
        let back = [Back::Park(3, vec![1], Vec::new())];
        let ok = "g".to_string();
        let run = Some(Replaced::Run(m.clone()));
        let out = stopped(
            &m,
            (&sp, &back),
            (&None, &|_| None),
            |_| String::new(),
            (Vec::new(), ok, run),
        );
        let left: Vec<&Cond> = out
            .iter()
            .filter(|(_, x)| matches!(x, Replaced::Note(UNREACHED)))
            .map(|(c, _)| c)
            .collect();
        assert_eq!(left.len(), 1);
        let Cond::S(t) = left[0] else {
            panic!("a constant");
        };
        assert!(t.contains(&not("g")), "{t}");
        assert!(out.iter().any(|(_, x)| matches!(x, Replaced::Stop(..))));
    }
}
