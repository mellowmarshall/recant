//! The bound lemma by per-step facts (#241): a loop's bound proved one
//! iteration at a time, in the integer reading of the IR
//! ([`crate::llvm_int`]), in place of the whole unrolled run
//! ([`crate::lift_marks::bound`], which stays as the fallback).
//!
//! **The facts.** The lifter proposes levels `P_1 .. P_n` for a loop of
//! header `h` it unrolls `n` times (`recant_lift::Steps`, untrusted). Each
//! level is a claim on the header's phi `g` and on a value `x` from
//! outside the loop. For the Newton step (rule 4), with `r` the integer
//! square root of `x` (the one number with `r^2 <= x < (r + 1)^2`), the level
//! `Some(c)` is `r <= g` and `2^c * (g - r - 1) <= r`, and `None` is `g = r`.
//! The checker proves, each as its own query:
//!
//! - **(E), the entry.** Every run from the function's entry that arrives
//!   at `h` has `P_1` there.
//! - **(S_k), each step**, `k` = 1 to `n - 1`. From `h`, with its phis and
//!   every value from outside the loop free words, a run with `P_k` that
//!   arrives at `h` again (by a back edge) has `P_{k+1}` there.
//! - **(X), the exit.** From `h` with `P_n`, no run arrives at `h` again.
//! - **The reading**, the lemmas of each function and width the facts
//!   read (`crate::llvm_int::lemmas`).
//!
//! **The composition.** The loop is entered once (it is the function's
//! only loop), and the values from outside it are the same in every
//! iteration (SSA: no iteration defines them). By (E), the first arrival
//! at `h` has `P_1`; by (S_k), the arrival after one with `P_k` has
//! `P_{k+1}`; so the `k`-th arrival has `P_k`, and by (X) the `n`-th takes
//! no back edge. So no run arrives at `h` more than `n` times, and the
//! function unrolled `n` times (`crate::llvm_unroll`) never reaches its
//! `Beyond`: the claim of the bound lemma. Each fact is about every run
//! that follows the bits ([`crate::llvm_int`]: poison is not read, and a
//! guarded panic ends the run with no arrival), so about every run that
//! meets the preconditions too.
//!
//! **The fallback.** The certificate ([`bound`]) is proved when every
//! fact and lemma is; else its verdict is the fallback's, the bound lemma
//! as before (in pieces, or whole), so a near miss is still refuted with
//! a counterexample (`crate::lift_pieces::by_halves`).

use crate::cert::{Certificate, Claim};
use crate::lift_pieces::Refine;
use crate::llvm_int::{self, S, T};
use crate::llvm_int_walk::{Q, app, arg, free_if_new, walk, widths};
use crate::llvm_ir::{Arg, Func};
use recant_lift::{Steps, Unrolled};
use std::collections::HashMap;

/// The level `c` of the Newton step on `g`, `r` the root (the module doc).
fn level(c: Option<u32>, g: &T, r: &T) -> T {
    match c {
        None => app("=", vec![g.clone(), r.clone()]),
        Some(c) => {
            let err = app("-", vec![g.clone(), r.clone(), T::Num(1)]);
            app(
                "and",
                vec![
                    app("<=", vec![r.clone(), g.clone()]),
                    app(
                        "<=",
                        vec![app("*", vec![T::Num(1i128 << c), err]), r.clone()],
                    ),
                ],
            )
        }
    }
}

/// `r`, declared as the integer square root of `x`.
fn root(q: &mut Q, x: &T) -> T {
    q.text += "(declare-const r Int)\n";
    let r = T::Var("r".into());
    let r1 = app("+", vec![r.clone(), T::Num(1)]);
    let def = app(
        "and",
        vec![
            app("<=", vec![T::Num(0), r.clone()]),
            app("<=", vec![app("*", vec![r.clone(), r.clone()]), x.clone()]),
            app("<", vec![x.clone(), app("*", vec![r1.clone(), r1])]),
        ],
    );
    q.text += &format!("(assert {})\n", def.text());
    r
}

fn fact(name: String, q: Q, claim: &T, inputs: Vec<String>) -> Certificate {
    let query =
        crate::lift_pieces::query(&q.text, &q.text, &[app("not", vec![claim.clone()]).text()]);
    Certificate {
        claim: Claim::LiftBound,
        name,
        query,
        inputs,
        lemmas: Vec::new(),
        refine: None,
    }
}

/// The facts of the Newton levels `levels` on the loop of header `h`
/// (the module doc), and the reading's functions they use.
pub fn facts(
    f: &Func,
    h: &str,
    g: &str,
    x: &str,
    levels: &[Option<u32>],
) -> Result<Vec<Certificate>, String> {
    let hi = f
        .blocks
        .iter()
        .position(|b| b.label == h)
        .ok_or("no loop header")?;
    let wid = widths(f);
    let name = |what: &str| format!("lift-bound {} (by steps: {what})", f.name);
    let first = *levels.first().ok_or("no levels")?;
    if let Some((n, w)) = wid.iter().find(|(_, w)| **w > llvm_int::MAX_WIDTH) {
        return Err(format!("%{n} is a {w}-bit word, wider than the reading's"));
    }
    let gw = *wid.get(g).ok_or(format!("no value %{g}"))?;
    if let Some(c) = levels.iter().flatten().find(|c| **c >= gw) {
        return Err(format!("the level {c} is not below the width {gw} of %{g}"));
    }
    // the steps first: each from h, then the entry
    let mut out = Vec::new();
    let mut used = Vec::new();
    // (S_k) and (X): one iteration from h, its phis free
    for (k, c) in levels.iter().enumerate() {
        let mut q = Q {
            text: String::new(),
            used: Vec::new(),
            n: 0,
        };
        let mut env = HashMap::new();
        for p in &f.blocks[hi].phis {
            let v = q.free(p.width);
            env.insert(p.name.clone(), (v, S::W(p.width)));
        }
        free_if_new(&mut q, &mut env, &Arg::Local(x.to_string()), &wid);
        let g0 = arg(&env, &Arg::Local(g.to_string()))?;
        let xv = arg(&env, &Arg::Local(x.to_string()))?;
        let arrivals = walk(&mut q, f, hi, h, &mut env)?;
        if arg(&env, &Arg::Local(x.to_string()))? != xv {
            return Err(format!("%{x} is defined in the loop"));
        }
        let r = root(&mut q, &xv);
        q.text += &format!("(assert {})\n", level(*c, &g0, &r).text());
        let next = levels.get(k + 1);
        let claims: Vec<T> = arrivals
            .iter()
            .map(|(gd, phis)| {
                Ok(match next {
                    Some(n) => app(
                        "=>",
                        vec![gd.clone(), level(*n, phis.get(g).ok_or("no phi g")?, &r)],
                    ),
                    None => app("not", vec![gd.clone()]),
                })
            })
            .collect::<Result<_, String>>()?;
        used.extend(q.used.clone());
        let what = match next {
            Some(_) => format!("step {}", k + 1),
            None => "the exit".to_string(),
        };
        let claim = app("and", [vec![T::Bool(true)], claims].concat());
        out.push(fact(name(&what), q, &claim, vec![g0.text(), xv.text()]));
    }
    // (E): from the entry, every arrival at h has P_1
    let mut q = Q {
        text: String::new(),
        used: Vec::new(),
        n: 0,
    };
    let mut env = HashMap::new();
    let mut inputs = Vec::new();
    for p in &f.params {
        let v = q.free(p.width);
        inputs.push(v.text());
        env.insert(p.name.clone(), (v, S::W(p.width)));
    }
    let arrivals = walk(&mut q, f, 0, h, &mut env)?;
    let xv = arg(&env, &Arg::Local(x.to_string()))?;
    let r = root(&mut q, &xv);
    let claims: Vec<T> = arrivals
        .iter()
        .map(|(gd, phis)| {
            Ok(app(
                "=>",
                vec![gd.clone(), level(first, phis.get(g).ok_or("no phi g")?, &r)],
            ))
        })
        .collect::<Result<_, String>>()?;
    used.extend(q.used.clone());
    let claim = app("and", [vec![T::Bool(true)], claims].concat());
    out.insert(0, fact(name("the entry"), q, &claim, inputs));
    used.sort();
    used.dedup();
    let mut lemmas = Vec::new();
    for (key, w) in used {
        let cases = llvm_int::lemmas(&key, w).ok_or(format!("no lemma for {key} at {w} bits"))?;
        for (case, decl, neg) in cases {
            let at = match case.is_empty() {
                true => String::new(),
                false => format!(", {case}"),
            };
            lemmas.push(Certificate {
                claim: Claim::LiftBound,
                name: format!("lift-bound int reading ({key} w{w}{at})"),
                query: crate::lift_pieces::query(&decl, &decl, &[neg]),
                inputs: vec!["a".into(), "b".into()],
                lemmas: Vec::new(),
                refine: None,
            });
        }
    }
    Ok([lemmas, out].concat())
}

/// The bound certificate of `f` (the function before unrolling) by the
/// steps `u` states: proved when each fact is, else `fallback`'s verdict.
/// `fallback` itself when `u` states no steps or they cannot be read.
pub fn bound(f: &Func, u: &Unrolled, fallback: Certificate) -> Certificate {
    let Some(Steps::Newton { g, x, levels }) = &u.steps else {
        return fallback;
    };
    if levels.len() != u.times {
        return fallback;
    }
    match facts(f, &u.block, g, x, levels) {
        Ok(lemmas) => Certificate {
            claim: Claim::LiftBound,
            name: format!("lift-bound {} (by steps)", f.name),
            query: "(check-sat)\n(reset)\n(assert false)\n(check-sat)\n".into(),
            inputs: Vec::new(),
            lemmas,
            refine: Some(Box::new(Refine::Steps(fallback))),
        },
        Err(_) => fallback,
    }
}

/// `lemmas` with the bound lemma replaced by its steps certificate
/// ([`bound`]) when `f`'s one unrolled loop states steps.
pub fn attach(f: &Func, unrolled: &[Unrolled], lemmas: &mut [Certificate]) {
    let ([u], Some(i)) = (
        unrolled,
        lemmas.iter().position(|c| c.claim == Claim::LiftBound),
    ) else {
        return;
    };
    lemmas[i] = bound(f, u, lemmas[i].clone());
}
