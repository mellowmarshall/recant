//! A statement's code run as its effect in a backend simulation
//! certificate ([`crate::sim_backend`]): the structural check's span
//! ([`crate::backend_struct::Span`]) replaces its words, forward
//! ([`crate::sim_call`]) and backward ([`crate::sim_back`]).
//!
//! **Forward**, from a machine that meets the span's start as terms
//! ([`Place::clean`]): the effect on the homes at the span's end; in a
//! module with memory or park flags, first the stops the structural
//! check's stop discipline found ([`crate::backend_struct::Stops`]), in
//! run order, each under its condition and no earlier one's: each operand
//! check's `TPark` (one of the registers it is the first to name parked),
//! then the memory or flag instance's stops as its lemma states them
//! ([`crate::backend_rules_mem`]): a guarded access `TPark` at its `SLTUX`
//! for a parked address register, `TPark` or `TMem` at its forward trap
//! stub for an address at or past `msize`, `TPark` at the access for a
//! parked `d`; an unguarded one `TPark` at its word; a park or burn `TPark`
//! for a parked `d`, a wake for the wrong flag, `PARKZ`/`WAKEZ` `TNull`
//! for a nonzero word. A stop's machine is the span's start with the
//! registers and data words the discipline found changed there
//! (`Stops::park`, `MemInst::moved`, encoded by R-MIR's words), its PC at
//! the stopping instruction; every flag and the memory as at the start.
//! It differs from the real machine only in the stopping instance's
//! temporaries, 0 here: where the state at a stop
//! ([`crate::backend_machine::at_stop`]) holds of it through a pool
//! register that is such a temporary, the word is 0 and the frame word 0,
//! so it holds of the real machine through the frame word.
//!
//! **Backward**, from a machine at the span's end with BR 0: where its
//! terms do not show that it meets the span's end ([`Place::needs`]: a
//! merged path's word in the condition register or a temporary, a word
//! that the encoding undid), every outcome below holds under the `Bool`
//! that it does (those words 0, those flags live, the condition register
//! the condition's word), from the machine with those words 0; and else
//! the path is [`NOWHERE`]. R-STEP then argues from a machine that meets
//! the span's end, as below. The effect undone at the span's start, when the forward run from there runs
//! without a stop to this machine (R-STEP gives the backward run then,
//! [`crate::sim_back`]): in a module with memory or park flags, when no
//! home register the code names is parked at the start (each flag on the
//! start, not this machine: an undone wake's own register is parked
//! there, so an operand check that names it gives no outcome but the
//! words, #427's review; the instance's own is otherwise checked by its
//! terms), an undone park finds its flag, an undone wake finds it live, a
//! `PARKZ`/`WAKEZ` word is 0, and a guarded access's address is below
//! `msize`. Else the path is one the forward run cannot take
//! ([`NOWHERE`], which no backward claim allows). A burn's span ends, from
//! its end, with `THorizon` at its `BURN w` (its lemma backward), after
//! the code after its instance is undone by R-STEP.

use crate::backend_struct::{Cache, Effect, LINK, Moved, SP, Span, Stops};
use crate::backend_terms::to_expr;
use crate::machine;
use crate::pisa::{Mach, Why};
use crate::pisa_hook::Replaced;
use crate::pisa_state::Data;
use crate::pisa_word::{Cond, Val, Words};
use crate::rmir_word::{Known, Words as RWords, undoing};
use crate::smtlib::{and, app, eq, lit, not};
use recant_backend::regs::Home;
use recant_emu::isa::Reg;
use recant_mir::ir::{Dir, FlagOp, MemOp, UpdateOp, Value};
use std::collections::HashMap;

/// The note of a backward path the forward run cannot take: no backward
/// claim allows it ([`crate::sim_back`]).
pub(crate) const NOWHERE: usize = 0;

/// Where a span runs: the variables' homes, the frame's last data word,
/// the condition register, and whether the module has park flags.
#[derive(Clone, Copy)]
pub(crate) struct Place<'a> {
    pub(crate) homes: &'a [Home],
    pub(crate) frame: u32,
    pub(crate) cond: u32,
    pub(crate) flags: bool,
    /// Backward, the stops by lemma where the guard is false (the backward
    /// form, [`crate::sim_stops`], #433); else that case is [`NOWHERE`].
    pub(crate) stops: bool,
}

impl Place<'_> {
    /// First pool register (`Layout::first_temp` is always `cond + 1`).
    fn first_temp(&self) -> u32 {
        self.cond + 1
    }

    /// What `m` must meet to be at a span's start (or, backward, its end)
    /// under spill cache `cache`: BR 0; every register but the homes, cached
    /// pool registers, r30 and r31 (and, with `cond` false, the condition
    /// register) equal to 0 (or `cache.at` for r29); every frame word that is
    /// not an uncached variable's home equal to 0; with park flags, every
    /// register that is no home live too, as the lemmas' temporaries are.
    fn needs(&self, m: &Mach, cond: bool, cache: &Cache) -> Option<(Vec<String>, Mach)> {
        if m.br != 0 {
            return None;
        }
        let homes = self.homes;
        let first = self.first_temp();
        let home = |r: u32| homes.contains(&Home::Reg(Reg::from_bits(r)));
        let cached_reg = |r: u32| {
            r >= first
                && ((r - first) as usize) < cache.held.len()
                && cache.held[(r - first) as usize].is_some()
        };
        let (mut need, mut out) = (Vec::new(), m.clone());
        for r in 1..30u32 {
            if home(r) || (!cond && r == self.cond) || cached_reg(r) {
                continue;
            }
            let expect = if r == recant_backend::regs::LAST_FREE {
                cache.at
            } else {
                0
            };
            if m.regs[r as usize] != Val::C(expect) {
                need.push(eq(&m.regs[r as usize].term(), &lit(32, u64::from(expect))));
                out.regs[r as usize] = Val::C(expect);
            }
        }
        let live_word = |a: u32| {
            homes
                .iter()
                .enumerate()
                .any(|(i, h)| *h == Home::Word(a) && cache.reg_of(i, first).is_none())
        };
        for a in (1..=self.frame).filter(|a| !live_word(*a)) {
            if m.word(a) != Val::C(0) {
                need.push(eq(&m.word(a).term(), &lit(32, 0)));
                out.mem.insert(a, Val::C(0));
            }
        }
        let live = machine::live();
        for r in (0..32u32).filter(|r| self.flags && !home(*r)) {
            if m.park[r as usize] != live {
                need.push(eq(&m.park[r as usize], &live));
                out.park[r as usize] = live.clone();
            }
        }
        Some((need, out))
    }

    /// Does `m` meet a span's start as terms ([`Place::needs`] with
    /// nothing to show)? Forward a span runs as its effect only then.
    fn clean(&self, m: &Mach, cond: bool, cache: &Cache) -> Option<Mach> {
        self.needs(m, cond, cache)
            .filter(|(n, _)| n.is_empty())
            .map(|x| x.1)
    }
}

/// The outcomes of the span `sp` from `m` run in `dir` (module doc):
/// forward, its stops and its effect on the homes at `sp.end`; backward
/// (`m` at `sp.end`), the effect undone at `start`, under what `m` must
/// meet ([`Place::needs`]). `None` when `m` does not meet the span's
/// start as terms ([`Place::clean`]; backward, when its BR is not 0), when
/// its expression reads past the homes, when an access finds no program
/// memory, or (backward) when an update reads the home it updates. An
/// update's word comes from `known`, so the update undoing it gives back
/// the word before. Condition code from 0 needs the condition register 0;
/// to 0, it needs the register to hold the condition's word, as the same
/// term (backward, under the `Bool` that it holds them).
pub(crate) fn effect(
    w: &mut Words,
    known: &mut Known,
    place: Place,
    m: &Mach,
    (start, sp): (u32, &Span),
    dir: Dir,
) -> Option<Vec<(Cond, Replaced)>> {
    let homes = place.homes;
    let first = place.first_temp();
    let (entry_cache, exit_cache) = match dir {
        Dir::Forward => (&sp.in_cache, &sp.out_cache),
        Dir::Backward => (&sp.out_cache, &sp.in_cache),
    };
    let get_at = |mach: &Mach, h: Home| match h {
        Home::Reg(r) => mach.regs[r.index()].clone(),
        Home::Word(a) => mach.word(a),
    };
    let get = |i: usize| get_at(m, entry_cache.place(homes, i, first));
    let env: HashMap<Value, String> = (0..homes.len())
        .map(|i| (Value(i as u32), get(i).term()))
        .collect();
    let flags = HashMap::new();
    let words = RWords {
        proc: "span",
        env: &env,
        flags: &flags,
    };
    // backward, what the end must meet as well as its terms: the
    // outcomes below hold under it, and else the path is NOWHERE
    let cond = !matches!(sp.effect, Effect::Cond(..));
    let (mut need, mut out) = match dir {
        Dir::Forward => (Vec::new(), place.clean(m, cond, entry_cache)?),
        Dir::Backward => place.needs(m, cond, entry_cache)?,
    };
    out.pc = match dir {
        Dir::Forward => sp.end,
        Dir::Backward => start,
    };
    let set = |out: &mut Mach, h: Home, v: Val| match h {
        Home::Reg(r) => out.regs[r.index()] = v,
        Home::Word(a) => _ = out.mem.insert(a, v),
    };
    if entry_cache != exit_cache {
        let mut moved_vals: Vec<(usize, Val)> = Vec::new();
        for var in entry_cache
            .held
            .iter()
            .chain(&exit_cache.held)
            .flatten()
            .copied()
        {
            if !moved_vals.iter().any(|(v, _)| *v == var) {
                moved_vals.push((var, get(var)));
            }
        }
        for (p, h) in entry_cache.held.iter().enumerate() {
            if h.is_some() {
                out.regs[(first + p as u32) as usize] = Val::C(0);
            }
        }
        for (var, val) in moved_vals {
            let dst = exit_cache.place(homes, var, first);
            if matches!(dst, Home::Reg(_)) {
                set(&mut out, homes[var], Val::C(0));
            }
            set(&mut out, dst, val);
        }
        out.regs[recant_backend::regs::LAST_FREE as usize] = Val::C(exit_cache.at);
    }
    // an access's address and the memory's array
    let mut access = None;
    match &sp.effect {
        Effect::Cond(e, tail) => {
            let x = words.expr(e).ok()?;
            let c = &mut out.regs[place.cond as usize];
            // from 0 to the condition's word, or back
            let (from, to) = match *tail == (dir == Dir::Forward) {
                true => (Val::C(0), Val::T(x)),
                false => (Val::T(x), Val::C(0)),
            };
            match c.term() == from.term() {
                true => {}
                // backward, the word must be it (a merged path's term)
                false if dir == Dir::Backward => need.push(eq(&c.term(), &from.term())),
                false => return None,
            }
            *c = to;
        }
        Effect::Update(op, k, e) => {
            if dir == Dir::Backward && reads(e, *k) {
                return None;
            }
            let e = words.expr(e).ok()?;
            let op = match dir {
                Dir::Forward => *op,
                Dir::Backward => undoing(*op),
            };
            let t = known.update_in(w.s, op, (&get(*k).term(), &e), true);
            set(&mut out, exit_cache.place(homes, *k, first), Val::T(t));
        }
        Effect::Swap(a, b) => {
            let (va, vb) = (get(*a), get(*b));
            set(&mut out, exit_cache.place(homes, *a, first), vb);
            set(&mut out, exit_cache.place(homes, *b, first), va);
        }
        // an exclusive or and an exchange each undo themselves
        Effect::Access(op, k, addr) => {
            // as an update: an address that reads its own variable is
            // not undone as its effect (the backend never makes one)
            if dir == Dir::Backward && reads(addr, *k) {
                return None;
            }
            let data = m.data.clone()?;
            let a = words.expr(addr).ok()?;
            let x = get(*k).term();
            // in `backend-back-sim` (`!place.stops`), each undoes the forward
            // run's term by name (#449); in the backward form (`place.stops`),
            // the R-MIR side runs `inv(P)` without folding memory operations,
            // so keeping the terms unfolded matches it (#490)
            let undo = dir == Dir::Backward && !place.stops;
            let new = match op {
                MemOp::Xor => {
                    let word = app("select", &[&data.array, &a]);
                    known.update_in(w.s, UpdateOp::Xor, (&x, &word), undo)
                }
                MemOp::Exch => {
                    let (array, word) = known.exchange(w.s, (&data.array, &a, &x), undo);
                    out.data = Some(Data { array, ..data });
                    word
                }
            };
            set(&mut out, exit_cache.place(homes, *k, first), Val::T(new));
            access = Some((a, data.size));
        }
        Effect::Flag(op, k) => {
            let d = sp.stops.inst.as_ref()?.d as usize;
            match (op, dir) {
                (FlagOp::Park { z }, Dir::Forward) | (FlagOp::Wake { z }, Dir::Backward) => {
                    out.park[d] = machine::flag(Some(*z));
                }
                (FlagOp::Wake { .. }, Dir::Forward) | (FlagOp::Park { .. }, Dir::Backward) => {
                    out.park[d] = machine::live();
                }
                (
                    FlagOp::InExch | FlagOp::OutCommit | FlagOp::UnInExch | FlagOp::UnOutCommit,
                    _,
                ) => return None,
                (FlagOp::Burn | FlagOp::Unburn, _) => {
                    set(&mut out, exit_cache.place(homes, *k, first), Val::C(0));
                }
            }
        }
    }
    // backward, the undone start must meet the span's zero set (#782)
    if dir == Dir::Backward {
        need.extend(crate::sim_zero::span_needs(&out, sp, (homes, first)));
        // and the end must have a cancel's word 0 (#786)
        let leaves = crate::sim_zero::span_leaves(m, sp, (homes, first));
        need.extend(leaves.iter().map(|t| crate::sim_zero::is_zero(t)));
        // and an unmasked access's start must read below its bound (#793)
        need.extend(crate::sim_range::span_below(&out, sp, (homes, first)));
    }
    let run = Replaced::Run(out);
    let bare = Stops {
        back: None,
        ..sp.stops.clone()
    };
    if bare == Stops::default() {
        return Some(match need.is_empty() {
            true => vec![(Cond::K(true), run)],
            false => guarded(and(&need), run),
        });
    }
    let word = |k: &usize| get(*k).term();
    match dir {
        Dir::Forward => {
            // the machine at a stop: the start, with what the check found moved
            let mut at_env = env.clone();
            at_env.insert(Value(SP), m.reg(30).term());
            at_env.insert(Value(LINK), m.reg(31).term());
            let side = RWords {
                proc: "span",
                env: &at_env,
                flags: &flags,
            };
            let at = |moved: &Moved, pc: u32| -> Option<Mach> {
                let mut here = m.clone();
                here.pc = pc;
                for (h, t) in moved {
                    let v = Val::T(side.expr(&to_expr(t)?).ok()?);
                    set(&mut here, *h, v);
                }
                Some(here)
            };
            forward(m, sp, &access, word, run, &at)
        }
        Dir::Backward => {
            // a stop's machine where a later instance wrote a home (#444):
            // the end's, with those homes' words over the start's
            let Replaced::Run(start) = &run else {
                return None;
            };
            let mut at_env: HashMap<Value, String> = (0..homes.len())
                .map(|i| {
                    let v = get_at(start, sp.in_cache.place(homes, i, first));
                    (Value(i as u32), v.term())
                })
                .collect();
            at_env.insert(Value(SP), m.reg(30).term());
            at_env.insert(Value(LINK), m.reg(31).term());
            let side = RWords {
                proc: "span",
                env: &at_env,
                flags: &flags,
            };
            let at = |moved: &Moved| -> Option<Mach> {
                let mut here = m.clone();
                for (h, t) in moved {
                    let v = Val::T(side.expr(&to_expr(t)?).ok()?);
                    set(&mut here, *h, v);
                }
                Some(here)
            };
            backward(m, (sp, place.stops), (&access, &at), word, (need, run))
        }
    }
}

/// `run` under `ok`, and else a path the forward run cannot take.
fn guarded(ok: String, run: Replaced) -> Vec<(Cond, Replaced)> {
    vec![
        (Cond::S(ok.clone()), run),
        (Cond::S(not(&ok)), Replaced::Note(NOWHERE)),
    ]
}

/// The forward outcomes of span `sp` from `m` in a module with park flags
/// (module doc); `access` an access's address and `msize`, `word` a
/// variable's word at the start.
fn forward(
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
                    FlagOp::InExch | FlagOp::OutCommit | FlagOp::UnInExch | FlagOp::UnOutCommit => {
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
/// with park flags (module doc), under `need` as well (what the end must
/// meet beyond its terms).
fn backward(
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
                FlagOp::InExch | FlagOp::OutCommit | FlagOp::UnInExch | FlagOp::UnOutCommit => {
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

/// Does `e` read position `k`?
fn reads(e: &recant_mir::ir::Expr, k: usize) -> bool {
    use recant_mir::ir::Expr;
    match e {
        Expr::Lit(_) => false,
        Expr::Val(v) => v.0 as usize == k,
        Expr::Bin(_, a, b) => reads(a, k) || reads(b, k),
        Expr::Not(a) | Expr::Shift(_, a, _) => reads(a, k),
    }
}

#[cfg(test)]
#[path = "sim_effect_guards.rs"]
mod guards;
