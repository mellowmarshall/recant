//! The bound lemma by per-step facts (#241): a loop's bound proved one
//! iteration at a time, in the integer reading of the IR
//! ([`crate::llvm_int`]), in place of the whole unrolled run
//! ([`crate::lift_marks::bound`], which stays as the fallback).
//!
//! **The facts.** The lifter proposes levels `P_1 .. P_n` for a loop of
//! header `h` it unrolls `n` times (`recant_lift::Steps`, untrusted), as
//! one of two chains: forward (Newton, rule 4), where `P_k` holds at the
//! `k`-th arrival at `h`, or backward (Euclid, rule 5, #243), where `P_j`
//! holds at the `j`-th arrival counted from the last.
//!
//! A forward level is a claim on the header's phi `g` and on a value `x`
//! from outside the loop. For the Newton step, with `r` the integer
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
//! A backward level is a claim on the header's phis `u`, `v`. For the
//! Euclid step (`v` and `u % v` on each back edge), the level `(b, a)` is
//! `v >= b`, and `u >= a` where `u > v`; `P_j` is `(F(j + 1), F(j + 2))`.
//! The checker proves, each as its own query, from `h` with its phis free
//! words that have `P_1` (the invariant) unless stated:
//!
//! - **(E), the entry.** As above: every arrival from the entry has `P_1`.
//! - **(B), the base.** Every arrival at `h` again has `P_1`.
//! - **(S_j), each step**, `j` = 1 to `n - 1`. A run that arrives at `h`
//!   again with `P_j` there started from `P_{j+1}`.
//! - **(T), the top.** No run arrives at `h` again with `P_n` there.
//! - **The reading**, as above.
//!
//! **The composition.** The loop is entered once (it is the function's
//! only loop), and the values from outside it are the same in every
//! iteration (SSA: no iteration defines them). Forward: by (E), the first
//! arrival at `h` has `P_1`; by (S_k), the arrival after one with `P_k`
//! has `P_{k+1}`; so the `k`-th arrival has `P_k`, and by (X) the `n`-th
//! takes no back edge. Backward: let a run arrive at `h` `m` times. By (E)
//! and (B), every arrival has `P_1`, so each fact's start applies to it;
//! the last has `P_1`, and by (S_j), an arrival followed by one with `P_j`
//! has `P_{j+1}`; so the `j`-th from the last has `P_j`, for `j <= m` and
//! `j <= n`. Were `m > n`, the `(n + 1)`-th from the last would be
//! followed by one with `P_n`, which (T) excludes; so `m <= n`. A
//! backward level reads only the phis, so a value from outside the loop
//! is free in each step, and any value it has is covered. Either way no
//! run arrives at `h` more than `n` times, and the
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
use crate::llvm_int_walk::{Arrival, Q, app, arg, free_if_new, walk, widths};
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

/// The level `(b, a)` of the Euclid step on `u`, `v` (the module doc).
fn fib((b, a): (u128, u128), u: &T, v: &T) -> Result<T, String> {
    let num = |n: u128| {
        i128::try_from(n)
            .map(T::Num)
            .map_err(|_| format!("the level {n} is too large"))
    };
    let above = app(
        "=>",
        vec![
            app(">", vec![u.clone(), v.clone()]),
            app(">=", vec![u.clone(), num(a)?]),
        ],
    );
    Ok(app("and", vec![app(">=", vec![v.clone(), num(b)?]), above]))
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

/// The conjunction of `claims` (true when there are none).
fn all(claims: Vec<T>) -> T {
    app("and", [vec![T::Bool(true)], claims].concat())
}

/// A phi's value at an arrival.
fn at<'a>(phis: &'a HashMap<String, T>, p: &str) -> Result<&'a T, String> {
    phis.get(p).ok_or(format!("no phi %{p}"))
}

/// The loop whose header is `h` in `f`: its block index, after the
/// widths are checked against the reading's.
fn header(f: &Func, h: &str) -> Result<usize, String> {
    if let Some((n, w)) = widths(f).iter().find(|(_, w)| **w > llvm_int::MAX_WIDTH) {
        return Err(format!("%{n} is a {w}-bit word, wider than the reading's"));
    }
    f.blocks
        .iter()
        .position(|b| b.label == h)
        .ok_or("no loop header".into())
}

/// One iteration from the header: the query, the start's values by name,
/// and each arrival at the header again.
type Iteration = (Q, HashMap<String, T>, Vec<Arrival>);

/// One iteration from the header `h` (block `hi`): its phis and the
/// values `outside` the loop free words.
fn iteration(f: &Func, hi: usize, h: &str, outside: &[&str]) -> Result<Iteration, String> {
    let wid = widths(f);
    let mut q = Q::new();
    let mut env = HashMap::new();
    for p in &f.blocks[hi].phis {
        let v = q.free(p.width);
        env.insert(p.name.clone(), (v, S::W(p.width)));
    }
    for x in outside {
        free_if_new(&mut q, &mut env, &Arg::Local(x.to_string()), &wid);
    }
    let start: HashMap<String, T> = env
        .iter()
        .map(|(n, (t, _))| (n.clone(), t.clone()))
        .collect();
    let arrivals = walk(&mut q, f, hi, h, &mut env)?;
    for x in outside {
        if Some(&arg(&env, &Arg::Local(x.to_string()))?) != start.get(*x) {
            return Err(format!("%{x} is defined in the loop"));
        }
    }
    Ok((q, start, arrivals))
}

/// The run from `f`'s entry to its arrivals at `h`, its parameters free
/// words: the query, the values by name, each arrival, and the inputs.
type Entry = (Q, HashMap<String, (T, S)>, Vec<Arrival>, Vec<String>);

fn entry(f: &Func, h: &str) -> Result<Entry, String> {
    let mut q = Q::new();
    let mut env = HashMap::new();
    let mut inputs = Vec::new();
    for p in &f.params {
        let v = q.free(p.width);
        inputs.push(v.text());
        env.insert(p.name.clone(), (v, S::W(p.width)));
    }
    let arrivals = walk(&mut q, f, 0, h, &mut env)?;
    Ok((q, env, arrivals, inputs))
}

/// The lemmas of the reading's functions and widths `used`
/// (`crate::llvm_int::lemmas`), each its own certificate.
fn reading(mut used: Vec<(String, u32)>) -> Result<Vec<Certificate>, String> {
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
    Ok(lemmas)
}

/// The name of `f`'s fact `what`.
fn named(f: &Func, what: &str) -> String {
    format!("lift-bound {} (by steps: {what})", f.name)
}

/// The facts of the Newton levels `levels` on the loop of header `h`
/// (the module doc, forward), after the reading's lemmas they use.
pub fn facts(
    f: &Func,
    h: &str,
    g: &str,
    x: &str,
    levels: &[Option<u32>],
) -> Result<Vec<Certificate>, String> {
    let hi = header(f, h)?;
    let first = *levels.first().ok_or("no levels")?;
    let gw = *widths(f).get(g).ok_or(format!("no value %{g}"))?;
    if let Some(c) = levels.iter().flatten().find(|c| **c >= gw) {
        return Err(format!("the level {c} is not below the width {gw} of %{g}"));
    }
    let mut out = Vec::new();
    let mut used = Vec::new();
    // (S_k) and (X): one iteration from h, its phis free
    for (k, c) in levels.iter().enumerate() {
        let (mut q, start, arrivals) = iteration(f, hi, h, &[x])?;
        let (g0, xv) = (at(&start, g)?.clone(), at(&start, x)?.clone());
        let r = root(&mut q, &xv);
        q.text += &format!("(assert {})\n", level(*c, &g0, &r).text());
        let next = levels.get(k + 1);
        let claims: Vec<T> = arrivals
            .iter()
            .map(|(gd, phis)| {
                Ok(match next {
                    Some(n) => app("=>", vec![gd.clone(), level(*n, at(phis, g)?, &r)]),
                    None => app("not", vec![gd.clone()]),
                })
            })
            .collect::<Result<_, String>>()?;
        used.extend(q.used.clone());
        let what = match next {
            Some(_) => format!("step {}", k + 1),
            None => "the exit".to_string(),
        };
        out.push(fact(
            named(f, &what),
            q,
            &all(claims),
            vec![g0.text(), xv.text()],
        ));
    }
    // (E): from the entry, every arrival at h has P_1
    let (mut q, env, arrivals, inputs) = entry(f, h)?;
    let xv = arg(&env, &Arg::Local(x.to_string()))?;
    let r = root(&mut q, &xv);
    let claims: Vec<T> = arrivals
        .iter()
        .map(|(gd, phis)| Ok(app("=>", vec![gd.clone(), level(first, at(phis, g)?, &r)])))
        .collect::<Result<_, String>>()?;
    used.extend(q.used.clone());
    out.insert(0, fact(named(f, "the entry"), q, &all(claims), inputs));
    Ok([reading(used)?, out].concat())
}

/// The facts of the Euclid levels `levels` on the loop of header `h`
/// (the module doc, backward), after the reading's lemmas they use.
pub fn euclid_facts(
    f: &Func,
    h: &str,
    u: &str,
    v: &str,
    levels: &[(u128, u128)],
) -> Result<Vec<Certificate>, String> {
    let hi = header(f, h)?;
    let base = *levels.first().ok_or("no levels")?;
    let mut out = Vec::new();
    let mut used = Vec::new();
    // (E): from the entry, every arrival at h has P_1
    let (q, _, arrivals, inputs) = entry(f, h)?;
    let claims: Vec<T> = arrivals
        .iter()
        .map(|(gd, phis)| {
            Ok(app(
                "=>",
                vec![gd.clone(), fib(base, at(phis, u)?, at(phis, v)?)?],
            ))
        })
        .collect::<Result<_, String>>()?;
    used.extend(q.used.clone());
    out.push(fact(named(f, "the entry"), q, &all(claims), inputs));
    // (B), (S_j) and (T): one iteration from h, its phis free with P_1
    let n = levels.len();
    for k in 0..=n {
        let (mut q, start, arrivals) = iteration(f, hi, h, &[])?;
        let (u0, v0) = (at(&start, u)?.clone(), at(&start, v)?.clone());
        q.text += &format!("(assert {})\n", fib(base, &u0, &v0)?.text());
        let claims: Vec<T> = arrivals
            .iter()
            .map(|(gd, phis)| {
                let (u1, v1) = (at(phis, u)?, at(phis, v)?);
                Ok(match k {
                    // (B)
                    0 => app("=>", vec![gd.clone(), fib(base, u1, v1)?]),
                    // (T)
                    k if k == n => app(
                        "not",
                        vec![app("and", vec![gd.clone(), fib(levels[n - 1], u1, v1)?])],
                    ),
                    // (S_k)
                    k => app(
                        "=>",
                        vec![
                            app("and", vec![gd.clone(), fib(levels[k - 1], u1, v1)?]),
                            fib(levels[k], &u0, &v0)?,
                        ],
                    ),
                })
            })
            .collect::<Result<_, String>>()?;
        used.extend(q.used.clone());
        let what = match k {
            0 => "the base".to_string(),
            k if k == n => "the top".to_string(),
            k => format!("step {k}"),
        };
        out.push(fact(
            named(f, &what),
            q,
            &all(claims),
            vec![u0.text(), v0.text()],
        ));
    }
    Ok([reading(used)?, out].concat())
}

/// The bound certificate of `f` (the function before unrolling) by the
/// steps `u` states: proved when each fact is, else `fallback`'s verdict.
/// `fallback` itself when `u` states no steps or they cannot be read.
pub fn bound(f: &Func, u: &Unrolled, fallback: Certificate) -> Certificate {
    let built = match &u.steps {
        Some(Steps::Newton { g, x, levels }) if levels.len() == u.times => {
            facts(f, &u.block, g, x, levels)
        }
        Some(Steps::Euclid { u: a, v, levels }) if levels.len() == u.times => {
            euclid_facts(f, &u.block, a, v, levels)
        }
        _ => return fallback,
    };
    match built {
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
