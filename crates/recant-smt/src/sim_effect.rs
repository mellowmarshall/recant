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

use crate::backend_struct::{Back, Cache, Effect, LINK, Moved, SP, Span};
use crate::backend_terms::to_expr;
use crate::machine;
use crate::pisa::Mach;
use crate::pisa_hook::Replaced;
use crate::pisa_state::Data;
use crate::pisa_word::{Cond, Val, Words};
use crate::rmir_word::{Known, Words as RWords, undoing};
use crate::sim_effect_stops::{backward, forward, guarded};
use crate::smtlib::{and, app, eq, lit};
use recant_backend::regs::Home;
use recant_mir::ir::{Dir, Expr, FlagOp, MemOp, UpdateOp, Value};
use std::collections::HashMap;

/// The note of a backward path the forward run cannot take: no backward
/// claim allows it ([`crate::sim_back`]).
pub(crate) const NOWHERE: usize = 0;

/// Where a span runs: the variables' homes, the frame's last data word,
/// the condition register, and whether the module has park flags.
#[derive(Clone, Copy)]
pub(crate) struct Place<'a> {
    pub(crate) homes: &'a [Home],
    pub(crate) reg_mask: u32,
    pub(crate) word_vars: &'a [Option<usize>],
    pub(crate) frame: u32,
    pub(crate) cond: u32,
    pub(crate) flags: bool,
    /// Backward, the stops by lemma where the guard is false (the backward
    /// form, [`crate::sim_stops`], #433); else that case is [`NOWHERE`].
    pub(crate) stops: bool,
}

struct NeedsFixes {
    regs: Vec<(usize, u32)>,
    words: Vec<u32>,
    parks: Vec<usize>,
}

impl NeedsFixes {
    fn apply(self, out: &mut Mach) {
        for (r, expect) in self.regs {
            out.regs[r] = Val::C(expect);
        }
        for a in self.words {
            out.mem.insert(a, Val::C(0));
        }
        if !self.parks.is_empty() {
            let live = machine::live();
            for r in self.parks {
                out.park[r] = live.clone();
            }
        }
    }
}

enum Plan {
    Cond(Val),
    Update(UpdateOp, usize, String, String),
    Swap(usize, usize, Val, Val),
    Access(MemOp, usize, Data, String, String),
    Flag(FlagOp, usize, usize),
}

impl Place<'_> {
    /// First pool register (`Layout::first_temp` is always `cond + 1`).
    fn first_temp(&self) -> u32 {
        self.cond + 1
    }

    /// Read-only check of what `m` must meet to be at a span's start (or,
    /// backward, its end) under spill cache `cache` (`NeedsFixes` holds the
    /// entries to clear when applying the span).
    fn check_needs(
        &self,
        m: &Mach,
        cond: bool,
        cache: &Cache,
    ) -> Option<(Vec<String>, NeedsFixes)> {
        if m.br != 0 {
            return None;
        }
        let first = self.first_temp();
        let home = |r: u32| r < 32 && (self.reg_mask & (1u32 << r)) != 0;
        let cached_reg = |r: u32| {
            r >= first
                && ((r - first) as usize) < cache.held.len()
                && cache.held[(r - first) as usize].is_some()
        };
        let mut need = Vec::new();
        let mut regs = Vec::new();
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
                regs.push((r as usize, expect));
            }
        }
        let mut words = Vec::new();
        if self.frame >= 1 {
            let zero = lit(32, 0);
            for (&a, val) in m.mem.range(1..=self.frame) {
                if *val == Val::C(0) {
                    continue;
                }
                let live = self
                    .word_vars
                    .get(a as usize)
                    .copied()
                    .flatten()
                    .is_some_and(|i| cache.reg_of(i, first).is_none());
                if !live {
                    need.push(eq(&val.term(), &zero));
                    words.push(a);
                }
            }
        }
        let mut parks = Vec::new();
        if self.flags {
            let live = machine::live();
            for r in (0..32u32).filter(|r| !home(*r)) {
                if m.park[r as usize] != live {
                    need.push(eq(&m.park[r as usize], &live));
                    parks.push(r as usize);
                }
            }
        }
        Some((need, NeedsFixes { regs, words, parks }))
    }
}

fn get_at(mach: &Mach, h: Home) -> Val {
    match h {
        Home::Reg(r) => mach.regs[r.index()].clone(),
        Home::Word(a) => mach.word(a),
    }
}

fn set_at(out: &mut Mach, h: Home, v: Val) {
    match h {
        Home::Reg(r) => out.regs[r.index()] = v,
        Home::Word(a) => _ = out.mem.insert(a, v),
    }
}

fn eval_with(
    e: &Expr,
    flags: &HashMap<String, String>,
    lookup: &dyn Fn(Value) -> Option<String>,
) -> Option<String> {
    let mut env = HashMap::new();
    e.each_value(&mut |v| {
        if !env.contains_key(&v)
            && let Some(t) = lookup(v)
        {
            env.insert(v, t);
        }
    });
    RWords {
        proc: "span",
        env: &env,
        flags,
    }
    .expr(e)
    .ok()
}

/// The outcomes of the span `sp` from `m` run in `dir` (module doc).
#[cfg(test)]
pub(crate) fn effect(
    w: &mut Words,
    known: &mut Known,
    place: Place,
    m: &Mach,
    (start, sp): (u32, &Span),
    dir: Dir,
) -> Option<Vec<(Cond, Replaced)>> {
    effect_owned(w, known, place, m.clone(), (start, sp), dir).0
}

/// Like [`effect`], taking ownership of `m` so stop-free spans mutate `m` in
/// place without cloning `Mach::mem`. Returns `(outcomes, preserved_m)` where
/// `preserved_m` is `Some(orig)` whenever `outcomes` is `None`, stops need the
/// pre-span state, or a backward caller may emit [`Replaced::Words`].
pub(crate) fn effect_owned(
    w: &mut Words,
    known: &mut Known,
    place: Place,
    mut m: Mach,
    (start, sp): (u32, &Span),
    dir: Dir,
) -> (Option<Vec<(Cond, Replaced)>>, Option<Mach>) {
    let homes = place.homes;
    let first = place.first_temp();
    let (entry_cache, exit_cache) = match dir {
        Dir::Forward => (&sp.in_cache, &sp.out_cache),
        Dir::Backward => (&sp.out_cache, &sp.in_cache),
    };
    let cond = !matches!(sp.effect, Effect::Cond(..));
    let Some((mut need, fixes)) = place.check_needs(&m, cond, entry_cache) else {
        return (None, Some(m));
    };
    if dir == Dir::Forward && !need.is_empty() {
        return (None, Some(m));
    }
    let flags = HashMap::new();
    let get = |mach: &Mach, i: usize| get_at(mach, entry_cache.place(homes, i, first));
    let lookup_entry =
        |v: Value| ((v.0 as usize) < homes.len()).then(|| get(&m, v.0 as usize).term());
    let plan = match &sp.effect {
        Effect::Cond(e, tail) => {
            let Some(x) = eval_with(e, &flags, &lookup_entry) else {
                return (None, Some(m));
            };
            let (from, to) = match *tail == (dir == Dir::Forward) {
                true => (Val::C(0), Val::T(x)),
                false => (Val::T(x), Val::C(0)),
            };
            let c = &m.regs[place.cond as usize];
            match c.term() == from.term() {
                true => {}
                false if dir == Dir::Backward => need.push(eq(&c.term(), &from.term())),
                false => return (None, Some(m)),
            }
            Plan::Cond(to)
        }
        Effect::Update(op, k, e) => {
            if dir == Dir::Backward && reads(e, *k) {
                return (None, Some(m));
            }
            let Some(e_term) = eval_with(e, &flags, &lookup_entry) else {
                return (None, Some(m));
            };
            Plan::Update(*op, *k, get(&m, *k).term(), e_term)
        }
        Effect::Swap(a, b) => Plan::Swap(*a, *b, get(&m, *a), get(&m, *b)),
        Effect::Access(op, k, addr) => {
            if dir == Dir::Backward && reads(addr, *k) {
                return (None, Some(m));
            }
            let Some(data) = m.data.clone() else {
                return (None, Some(m));
            };
            let Some(a) = eval_with(addr, &flags, &lookup_entry) else {
                return (None, Some(m));
            };
            Plan::Access(*op, *k, data, a, get(&m, *k).term())
        }
        Effect::Flag(op, k) => {
            let Some(inst) = sp.stops.inst.as_ref() else {
                return (None, Some(m));
            };
            if matches!(
                op,
                FlagOp::InExch
                    | FlagOp::InEnd
                    | FlagOp::OutCommit
                    | FlagOp::UnInExch
                    | FlagOp::UnInEnd
                    | FlagOp::UnOutCommit
            ) {
                return (None, Some(m));
            }
            Plan::Flag(*op, *k, inst.d as usize)
        }
    };
    let moved_vals = if entry_cache != exit_cache {
        let mut vals: Vec<(usize, Val)> = Vec::new();
        for var in entry_cache
            .held
            .iter()
            .chain(&exit_cache.held)
            .flatten()
            .copied()
        {
            if !vals.iter().any(|(v, _)| *v == var) {
                vals.push((var, get(&m, var)));
            }
        }
        vals
    } else {
        Vec::new()
    };
    let back_leaves = if dir == Dir::Backward {
        crate::sim_zero::span_leaves(&m, sp, (homes, first))
    } else {
        Vec::new()
    };
    let bare_empty =
        sp.stops.park.is_empty() && sp.stops.inst.is_none() && sp.stops.named.is_empty();
    let keep_orig = !bare_empty
        || (dir == Dir::Backward
            && place.stops
            && (!need.is_empty()
                || !back_leaves.is_empty()
                || !sp.zero_in.is_empty()
                || sp.below.is_some()
                || sp.below_expr.is_some()));
    let orig = keep_orig.then(|| m.clone());
    fixes.apply(&mut m);
    m.pc = match dir {
        Dir::Forward => sp.end,
        Dir::Backward => start,
    };
    if entry_cache != exit_cache {
        for (p, h) in entry_cache.held.iter().enumerate() {
            if h.is_some() {
                m.regs[(first + p as u32) as usize] = Val::C(0);
            }
        }
        for (var, val) in moved_vals {
            let dst = exit_cache.place(homes, var, first);
            if matches!(dst, Home::Reg(_)) {
                set_at(&mut m, homes[var], Val::C(0));
            }
            set_at(&mut m, dst, val);
        }
        m.regs[recant_backend::regs::LAST_FREE as usize] = Val::C(exit_cache.at);
    }
    let mut access = None;
    match plan {
        Plan::Cond(to) => m.regs[place.cond as usize] = to,
        Plan::Update(op, k, old_k, e_term) => {
            let op = match dir {
                Dir::Forward => op,
                Dir::Backward => undoing(op),
            };
            let t = known.update_in(w.s, op, (&old_k, &e_term), true);
            set_at(&mut m, exit_cache.place(homes, k, first), Val::T(t));
        }
        Plan::Swap(a, b, va, vb) => {
            set_at(&mut m, exit_cache.place(homes, a, first), vb);
            set_at(&mut m, exit_cache.place(homes, b, first), va);
        }
        Plan::Access(op, k, data, a, x) => {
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
                    m.data = Some(Data { array, ..data });
                    word
                }
            };
            set_at(&mut m, exit_cache.place(homes, k, first), Val::T(new));
            access = Some((a, data.size));
        }
        Plan::Flag(op, k, d) => match (op, dir) {
            (FlagOp::Park { z }, Dir::Forward) | (FlagOp::Wake { z }, Dir::Backward) => {
                m.park[d] = machine::flag(Some(z));
            }
            (FlagOp::Wake { .. }, Dir::Forward) | (FlagOp::Park { .. }, Dir::Backward) => {
                m.park[d] = machine::live();
            }
            (FlagOp::Burn | FlagOp::Unburn, _) => {
                set_at(&mut m, exit_cache.place(homes, k, first), Val::C(0));
            }
            _ => unreachable!(),
        },
    }
    if dir == Dir::Backward {
        need.extend(crate::sim_zero::span_needs(&m, sp, (homes, first)));
        need.extend(back_leaves.iter().map(|t| crate::sim_zero::is_zero(t)));
        need.extend(crate::sim_range::span_below(&m, sp, (homes, first)));
    }
    if bare_empty {
        let run = Replaced::Run(m);
        let outs = match need.is_empty() {
            true => vec![(Cond::K(true), run)],
            false => guarded(and(&need), run),
        };
        return (Some(outs), orig);
    }
    let orig_m = orig.as_ref().expect("orig preserved when stops present");
    let word = |k: &usize| get(orig_m, *k).term();
    let res = match dir {
        Dir::Forward => {
            let lookup = |v: Value| match v.0 {
                SP => Some(orig_m.reg(30).term()),
                LINK => Some(orig_m.reg(31).term()),
                i if (i as usize) < homes.len() => Some(get(orig_m, i as usize).term()),
                _ => None,
            };
            let at = |moved: &Moved, pc: u32| -> Option<Mach> {
                let mut here = orig_m.clone();
                here.pc = pc;
                for (h, t) in moved {
                    let v = Val::T(eval_with(&to_expr(t)?, &flags, &lookup)?);
                    set_at(&mut here, *h, v);
                }
                Some(here)
            };
            forward(orig_m, sp, &access, word, Replaced::Run(m), &at)
        }
        Dir::Backward => {
            let mut back_env: HashMap<Value, String> = HashMap::new();
            if place.stops
                && let Some(backs) = &sp.stops.back
            {
                for b in backs {
                    if let Back::Park(_, _, moved) = b {
                        for (_, t) in moved {
                            if let Some(expr) = to_expr(t) {
                                expr.each_value(&mut |v| {
                                    if back_env.contains_key(&v) {
                                        return;
                                    }
                                    let term = match v.0 {
                                        SP => Some(orig_m.reg(30).term()),
                                        LINK => Some(orig_m.reg(31).term()),
                                        i if (i as usize) < homes.len() => Some(
                                            get_at(&m, sp.in_cache.place(homes, i as usize, first))
                                                .term(),
                                        ),
                                        _ => None,
                                    };
                                    if let Some(t) = term {
                                        back_env.insert(v, t);
                                    }
                                });
                            }
                        }
                    }
                }
            }
            let side = RWords {
                proc: "span",
                env: &back_env,
                flags: &flags,
            };
            let at = |moved: &Moved| -> Option<Mach> {
                let mut here = orig_m.clone();
                for (h, t) in moved {
                    let v = Val::T(side.expr(&to_expr(t)?).ok()?);
                    set_at(&mut here, *h, v);
                }
                Some(here)
            };
            backward(
                orig_m,
                (sp, place.stops),
                (&access, &at),
                word,
                (need, Replaced::Run(m)),
            )
        }
    };
    (res, orig)
}

/// Does `e` read position `k`?
fn reads(e: &Expr, k: usize) -> bool {
    match e {
        Expr::Lit(_) => false,
        Expr::Val(v) => v.0 as usize == k,
        Expr::Bin(_, a, b) => reads(a, k) || reads(b, k),
        Expr::Not(a) | Expr::Shift(_, a, _) => reads(a, k),
        Expr::Wide(_, args) => args.iter().any(|a| reads(a, k)),
    }
}

#[cfg(test)]
#[path = "sim_effect_guards.rs"]
mod guards;
