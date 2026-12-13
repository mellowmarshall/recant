//! Forward and backward stop-discipline outcomes for statement spans
//! ([`crate::sim_effect`]).

use crate::backend_struct::{Effect, Moved, Span};
use crate::machine;
use crate::pisa::{Mach, Why};
use crate::pisa_hook::Replaced;
use crate::pisa_word::Cond;
use crate::sim_effect::NOWHERE;
use crate::smtlib::{and, app, eq, lit, not};
use recant_mir::ir::FlagOp;

/// `run` under `ok`, and else a path the forward run cannot take.
pub(crate) fn guarded(ok: String, run: Replaced) -> Vec<(Cond, Replaced)> {
    vec![
        (Cond::S(ok.clone()), run),
        (Cond::S(not(&ok)), Replaced::Note(NOWHERE)),
    ]
}

/// The forward outcomes of span `sp` from `m` in a module with park flags
/// ([`crate::sim_effect`]); `access` an access's address and `msize`,
/// `word` a variable's word at the start.
pub(crate) fn forward(
    m: &Mach,
    sp: &Span,
    access: &Option<(String, u32)>,
    word: impl Fn(&usize) -> String,
    run: Replaced,
    at_m: &dyn Fn(&Moved, u32) -> Option<Mach>,
) -> Option<Vec<(Cond, Replaced)>> {
    let parked = |r: u32| machine::parked(&m.park[r as usize]);
    let mut list: Vec<(String, Why, u32, &Moved)> = Vec::new();
    for (at, regs, moved) in &sp.stops.park {
        let ps: Vec<String> = regs.iter().map(|r| parked(*r)).collect();
        list.push((machine::any(&ps), Why::TPark, *at, moved));
    }
    let none = Moved::new();
    let mut inst_list: Vec<(String, Why, u32)> = Vec::new();
    if let Some(i) = &sp.stops.inst {
        let list = &mut inst_list;
        let (pd, at) = (parked(i.d), i.at);
        match (&sp.effect, access, i.guard) {
            (Effect::Access(..), _, None) => {
                list.push((machine::any(&[pd, parked(i.a)]), Why::TPark, at));
            }
            (Effect::Access(..), Some((a, size)), Some((check, stub, acc))) => {
                let out = not(&app("bvult", &[a, &lit(32, u64::from(*size))]));
                list.push((parked(i.a), Why::TPark, at + check));
                list.push((and(&[out.clone(), pd.clone()]), Why::TPark, at + stub));
                list.push((out, Why::TMem, at + stub));
                list.push((pd, Why::TPark, at + acc));
            }
            (Effect::Flag(op, k), _, _) => {
                let nonzero = not(&eq(&word(k), &lit(32, 0)));
                let (wrong, z) = match op {
                    FlagOp::Park { z } => (pd, *z),
                    FlagOp::Wake { z } => (
                        machine::not_flag(&m.park[i.d as usize], &machine::flag(Some(*z))),
                        *z,
                    ),
                    FlagOp::InExch
                    | FlagOp::InEnd
                    | FlagOp::OutCommit
                    | FlagOp::UnInExch
                    | FlagOp::UnInEnd
                    | FlagOp::UnOutCommit => {
                        return None;
                    }
                    FlagOp::Burn | FlagOp::Unburn => (pd, false),
                };
                list.push((wrong, Why::TPark, at));
                if z {
                    list.push((nonzero, Why::TNull, at));
                }
            }
            _ => {}
        }
    }
    let moved = sp.stops.inst.as_ref().map_or(&none, |i| &i.moved);
    list.extend(
        inst_list
            .into_iter()
            .map(|(c, why, at)| (c, why, at, moved)),
    );
    let mut outs = Vec::new();
    let mut pass: Vec<String> = Vec::new();
    for (c, why, at, moved) in list {
        if c == "false" {
            continue;
        }
        let here = at_m(moved, at)?;
        let mut g = pass.clone();
        g.push(c.clone());
        outs.push((Cond::S(and(&g)), Replaced::Stop(why, here)));
        pass.push(not(&c));
    }
    let go = match pass.is_empty() {
        true => Cond::K(true),
        false => Cond::S(and(&pass)),
    };
    outs.push((go, run));
    Some(outs)
}

/// The backward outcomes of span `sp` from `m` at its end, in a module
/// with park flags ([`crate::sim_effect`]), under `need` as well (what
/// the end must meet beyond its terms).
pub(crate) fn backward(
    m: &Mach,
    (sp, stops): (&Span, bool),
    (access, at): (&Option<(String, u32)>, crate::sim_stops::MovedAt),
    word: impl Fn(&usize) -> String,
    (need, run): (Vec<String>, Replaced),
) -> Option<Vec<(Cond, Replaced)>> {
    // the backward stops by lemma where the guard is false (#433)
    let back = sp.stops.back.as_deref().filter(|_| stops);
    let inst = sp.stops.inst.as_ref();
    let own = match &sp.effect {
        Effect::Flag(FlagOp::Park { .. } | FlagOp::Wake { .. }, _) => inst.map(|i| i.d),
        _ => None,
    };
    // the forward run from the start `S` stops at an operand check where
    // one of its registers is parked in `S` (#427's review): so each
    // check is on `S`'s flags, which are `m`'s but the instance's own
    // (an undone park's live, an undone wake's parked). The instance's
    // own register is checked by the instance's own terms below, and by
    // an operand check that names it
    let Replaced::Run(start) = &run else {
        return None;
    };
    let checked = |r: u32| sp.stops.park.iter().any(|(_, rs, _)| rs.contains(&r));
    let ps: Vec<String> = sp
        .stops
        .named
        .iter()
        .filter(|r| Some(**r) != own || checked(**r))
        .map(|r| machine::parked(&start.park[*r as usize]))
        .collect();
    // a check of a register parked in `S` as a literal: the forward run
    // from `S` stops there, so it never ends at `m`
    if ps.iter().any(|p| p == "true") && back.is_none() {
        return Some(vec![(Cond::K(true), Replaced::Note(NOWHERE))]);
    }
    let needs = need.clone();
    let mut ok = need;
    if !ps.is_empty() {
        ok.push(not(&machine::any(&ps)));
    }
    match (&sp.effect, access, inst) {
        (Effect::Access(..), Some((a, size)), Some(i)) if i.guard.is_some() => {
            ok.push(app("bvult", &[a, &lit(32, u64::from(*size))]));
        }
        (Effect::Flag(op, k), _, Some(i)) => {
            let zero = eq(&word(k), &lit(32, 0));
            let f = &m.park[i.d as usize];
            match op {
                FlagOp::Park { z } => {
                    ok.push(eq(f, &machine::flag(Some(*z))));
                    ok.extend(z.then_some(zero));
                }
                FlagOp::Wake { z } => {
                    ok.push(eq(f, &machine::live()));
                    ok.extend(z.then_some(zero));
                }
                FlagOp::InExch
                | FlagOp::InEnd
                | FlagOp::OutCommit
                | FlagOp::UnInExch
                | FlagOp::UnInEnd
                | FlagOp::UnOutCommit => {
                    return None;
                }
                FlagOp::Burn | FlagOp::Unburn => {
                    // its instance ends the span: the backward run meets
                    // its `BURN w` first
                    if sp.end != i.at + 2 {
                        return None;
                    }
                    if let Some(b) = back {
                        let ok = and(&ok);
                        let stops = crate::sim_stops::stopped(
                            m,
                            (sp, b),
                            (access, at),
                            word,
                            (needs, ok, None),
                        );
                        return Some(stops);
                    }
                    let mut here = m.clone();
                    here.pc = i.at + 2;
                    let ok = and(&ok);
                    return Some(vec![
                        (Cond::S(ok.clone()), Replaced::Stop(Why::THorizon, here)),
                        (Cond::S(not(&ok)), Replaced::Note(NOWHERE)),
                    ]);
                }
            }
        }
        _ => {}
    }
    if let Some(b) = back {
        let ok = and(&ok);
        return Some(crate::sim_stops::stopped(
            m,
            (sp, b),
            (access, at),
            word,
            (needs, ok, Some(run)),
        ));
    }
    Some(guarded(and(&ok), run))
}
