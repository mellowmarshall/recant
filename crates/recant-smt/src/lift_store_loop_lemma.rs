//! The lemmas of a store loop (#2039, [`crate::llvm_store_loop`]), proved
//! by induction on its passes, never by unrolling it. Each reads the
//! function (its other loops unrolled as the lifter states) in two
//! segments of [`crate::llvm_walk`], cut at the loop's header `h`:
//!
//! - **from the entry** to `h` or a return: the run before the loop, or
//!   one that skips it; its one arrival at `h` (guard `e`) gives the values
//!   defined before the loop, and each counter's start;
//! - **one pass**: from `h` with those values and each counter a free word
//!   `P`, under `ctx = e ∧ Inv(P)`, to the back edge, a return after the
//!   loop, or past an unrolled loop's last iteration.
//!
//! **The invariant** `Inv(P)`: the exit counter `n` (it starts at 0) is
//! below the limit `L`, `n <u L`, and each other counter is its start plus
//! `n`. No word of `P` is poison.
//!
//! - `lift-loop invariant`: `e ⇒ Inv(start)`, and `ctx ∧ back ⇒ Inv(P')`
//!   for each arrival of the pass at `h` (the latch's edge, the one edge
//!   into `h` from the loop; a pass that arrives elsewhere, or never, is
//!   refused), `P'` its counters' values. By induction every pass of every run
//!   that reaches the loop starts in a state `Inv` holds in, with the
//!   values before the loop the first segment's. Each pass's index of the
//!   exit counter is then its count of passes before it, below `2^32`.
//! - `lift-loop access bound`: no run reaches a run-time load or store
//!   whose index is poison or past its slice's length or capacity
//!   (`oob`): in the first segment, or in a pass under `ctx`. It stands for
//!   the whole-function access bound of `crate::lift_load` in a function
//!   with a store loop.
//! - `lift-loop bound`: no run goes past an unrolled loop's last iteration
//!   (`beyond`), in the first segment or in a pass under `ctx`: the
//!   whole-function bound of `crate::lift_marks` in such a function.
//!
//! The preconditions of the first segment are premises as in the
//! whole-function lemmas; a pass's are premises under `ctx` only, so they
//! never rule out a run of the first segment. A pass's memory is the one
//! at the loop's entry: the loop loads no slice it stores, and no other
//! word changes.

use crate::cert::{Certificate, Claim, two_checks};
use crate::llvm_bv::{V, operand, value};
use crate::llvm_ir::{Arg, Func};
use crate::llvm_store_loop::StoreLoop;
use crate::llvm_walk::{self, Walked};
use crate::smtlib::{Script, Sort, and, app, eq, not, or};
use std::collections::{BTreeSet, HashMap};

/// The two segments and the terms the lemmas read.
struct Encoded {
    s: Script,
    params: Vec<String>,
    ctx: String,
    start: String,
    pass: Walked,
    first: Walked,
}

/// `Inv` on the counters' values `at` (module documentation).
fn inv(f: &Func, sl: &StoreLoop, at: &HashMap<String, V>, limit: &V) -> Result<String, String> {
    let get = |n: &str| at.get(n).cloned().ok_or(format!("%{n} is not defined"));
    let n = get(&sl.counters[sl.test].phi)?;
    let mut out = vec![
        not(&n.poison),
        not(&limit.poison),
        app("bvult", &[&n.bits, &limit.bits]),
    ];
    let latch = &f.blocks[sl.latch].label;
    for c in &sl.counters {
        let phi = f.blocks[sl.header].phis.iter().find(|p| p.name == c.phi);
        let start = phi.and_then(|p| p.incoming.iter().find(|(_, l)| l != latch));
        let Some((Arg::Int(k), _)) = start else {
            return Err(format!("the counter `%{}` has no integer start", c.phi));
        };
        let x = get(&c.phi)?;
        let want = app("bvadd", &[&crate::smtlib::lit(32, *k), &n.bits]);
        out.extend([not(&x.poison), eq(&x.bits, &want)]);
    }
    Ok(and(&out))
}

fn encode(f: &Func, sl: &StoreLoop, what: &str) -> Result<Encoded, String> {
    let mut s = Script::new();
    s.comment(what);
    crate::llvm_scall::declare(&mut s, f);
    let tables = crate::llvm_mem::declare(&mut s, f);
    let (env, pre, params) = llvm_walk::params(&mut s, f, "b").map_err(|e| e.to_string())?;
    let cuts = BTreeSet::from([sl.header]);
    let first =
        llvm_walk::walk(&mut s, f, "e", (0, env, None), &cuts).map_err(|e| e.to_string())?;
    let [arrival] = &first.arrivals[..] else {
        return Err("the store loop is not entered by exactly one edge".into());
    };
    let limit = operand(&arrival.env, &sl.limit, 32)?;
    let start = inv(f, sl, &arrival.env, &limit)?;
    let mut at = arrival.env.clone();
    for (i, c) in sl.counters.iter().enumerate() {
        let x = s.declare(&format!("ph{i}"), Sort::Bv(32));
        at.insert(c.phi.clone(), value(&x, "false", 32));
    }
    let ctx = and(&[arrival.guard.clone(), inv(f, sl, &at, &limit)?]);
    let ctx = s.define("ctx", Sort::Bool, &ctx);
    let from = (sl.header, at, arrival.mem.clone());
    let pass = llvm_walk::walk(&mut s, f, "l", from, &cuts).map_err(|e| e.to_string())?;
    for (n, t) in pre.iter().chain(tables.iter().flatten()).chain(&first.pre) {
        s.assert_named(n, t);
    }
    for (n, t) in &pass.pre {
        s.assert_named(n, &app("=>", &[&ctx, t]));
    }
    if pass.arrivals.is_empty() || pass.arrivals.iter().any(|a| a.block != sl.header) {
        return Err("a pass does not arrive at the header only by its back edge".into());
    }
    let mut back = Vec::new();
    for a in &pass.arrivals {
        back.push(and(&[a.guard.clone(), not(&inv(f, sl, &a.env, &limit)?)]));
    }
    let start = and(&[arrival.guard.clone(), not(&start)]);
    let start = or(&[start, and(&[ctx.clone(), or(&back)])]);
    Ok(Encoded {
        s,
        params,
        ctx,
        start,
        pass,
        first,
    })
}

fn lemma(e: Encoded, (name, claim): (&str, Claim), bad: String) -> Certificate {
    let premises = e.s.clone();
    let mut s = e.s;
    s.assert_named("loop_fails", &bad);
    Certificate {
        claim,
        name: name.to_string(),
        query: two_checks(&premises, &s),
        inputs: e.params,
        lemmas: Vec::new(),
        refine: None,
    }
}

/// The invariant and bound lemmas of `f`'s store loop `sl` (module
/// documentation).
pub(crate) fn lemmas(f: &Func, sl: &StoreLoop) -> Result<Vec<Certificate>, String> {
    let head = |claim: &str| {
        format!(
            "recant-smt lift-rule lemma: the store loop `%{}` of {}\nclaim: {claim}",
            f.blocks[sl.header].label, f.name
        )
    };
    let e = encode(
        f,
        sl,
        &head(
            "Inv holds where the run enters the loop, and a pass from Inv that takes the back edge keeps it",
        ),
    )?;
    let bad = e.start.clone();
    let invariant = lemma(e, ("lift-loop invariant", Claim::LiftRule), bad);
    let e = encode(
        f,
        sl,
        &head(
            "no run goes past an unrolled loop's last iteration, before the loop or in a pass from Inv",
        ),
    )?;
    let pass = and(&[e.ctx.clone(), or(&e.pass.beyond)]);
    let bad = or(&[or(&e.first.beyond), pass]);
    let bound = lemma(e, ("lift-loop bound", Claim::LiftBound), bad);
    Ok(vec![invariant, bound])
}

/// The access bound lemma of `f`'s store loop, if `f` has one (module
/// documentation).
pub(crate) fn access(f: &Func) -> Result<Option<Certificate>, String> {
    let Some(sl) = crate::llvm_store_loop::read(f)?.pop() else {
        return Ok(None);
    };
    let what = format!(
        "recant-smt lift-rule lemma: slice access bound of {} with the store loop `%{}`\nclaim: no run reaches a load or store whose index is poison, at or past the slice length, or at or past the placed capacity, before the loop or in a pass from Inv",
        f.name, f.blocks[sl.header].label
    );
    let e = encode(f, &sl, &what)?;
    let pass = and(&[e.ctx.clone(), or(&e.pass.oob)]);
    let bad = or(&[or(&e.first.oob), pass]);
    Ok(Some(lemma(
        e,
        ("lift-loop access bound", Claim::LiftRule),
        bad,
    )))
}
