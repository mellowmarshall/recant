//! The run of an LLVM function between two points in the integer reading
//! (`crate::llvm_int`, #241), for the bound's per-step facts
//! (`crate::lift_steps`): from a start block with given values to each
//! arrival at a cut block (a loop header). The blocks are visited in a
//! topological order, each with a guard, as `crate::llvm_walk` does in
//! bit-vectors: a conditional branch splits the guard on its condition, a
//! phi is the incoming value of the edge the run came by, and a guarded
//! panic or a false `llvm.assume` ends the run. Each instruction's bits
//! are `crate::llvm_bv`'s, read in integers; a value read and not given
//! is a free word.

use crate::llvm_bv::{V, parts};
use crate::llvm_int::{self, S, T};
use crate::llvm_ir::{Arg, Func, Kind, Term};
use std::collections::{BTreeMap, HashMap, HashSet};

/// A query being built: its text, and the reading's functions it uses.
pub(crate) struct Q {
    pub(crate) text: String,
    pub(crate) used: Vec<(String, u32)>,
    pub(crate) n: usize,
}

impl Q {
    /// An empty query.
    pub(crate) fn new() -> Q {
        Q {
            text: String::new(),
            used: Vec::new(),
            n: 0,
        }
    }

    pub(crate) fn define(&mut self, t: &T, s: S) -> T {
        self.n += 1;
        let name = format!("i{}", self.n);
        let sort = if s == S::B { "Bool" } else { "Int" };
        self.text += &format!("(define-fun {name} () {sort} {})\n", t.text());
        T::Var(name)
    }

    /// A free `w`-bit word.
    pub(crate) fn free(&mut self, w: u32) -> T {
        self.n += 1;
        let name = format!("i{}", self.n);
        self.text += &format!(
            "(declare-const {name} Int)\n(assert (and (<= 0 {name}) (< {name} {})))\n",
            1i128 << w
        );
        T::Var(name)
    }
}

pub(crate) fn app(f: &'static str, a: Vec<T>) -> T {
    T::App(f, a)
}

/// The width of every value of `f`, by name.
pub(crate) fn widths(f: &Func) -> HashMap<String, u32> {
    let mut w: HashMap<String, u32> = f.params.iter().map(|p| (p.name.clone(), p.width)).collect();
    for b in &f.blocks {
        w.extend(b.phis.iter().map(|p| (p.name.clone(), p.width)));
        w.extend(
            b.insts
                .iter()
                .filter_map(|i| i.name.clone().map(|n| (n, i.width))),
        );
    }
    w
}

/// An arrival at the cut block: its guard, and the cut block's phis.
pub(crate) type Arrival = (T, HashMap<String, T>);

/// The run from block `start` (its phis already in `env`) to the block
/// `cut`, in the integer reading: each arrival at `cut`. A value read and
/// not in `env` is a free word. A cycle that does not pass `cut` is
/// refused.
pub(crate) fn walk(
    q: &mut Q,
    f: &Func,
    start: usize,
    cut: &str,
    env: &mut HashMap<String, (T, S)>,
) -> Result<Vec<Arrival>, String> {
    let index: HashMap<&str, usize> = f
        .blocks
        .iter()
        .enumerate()
        .map(|(i, b)| (b.label.as_str(), i))
        .collect();
    let succ = |b: usize| -> Vec<usize> {
        let ls: Vec<&String> = match &f.blocks[b].term {
            Term::Br(l) => vec![l],
            Term::CondBr(_, t, e) => vec![t, e],
            Term::Ret(_) | Term::Beyond => vec![],
        };
        ls.into_iter()
            .filter(|l| *l != cut)
            .filter_map(|l| index.get(l.as_str()).copied())
            .collect()
    };
    // a topological order from `start`, no edge into `cut` followed
    let (mut order, mut done, mut open) = (Vec::new(), HashSet::new(), HashSet::new());
    fn visit(
        b: usize,
        succ: &dyn Fn(usize) -> Vec<usize>,
        st: (&mut Vec<usize>, &mut HashSet<usize>, &mut HashSet<usize>),
    ) -> Result<(), String> {
        let (order, done, open) = st;
        if done.contains(&b) {
            return Ok(());
        }
        if !open.insert(b) {
            return Err("a cycle that does not pass the loop header".into());
        }
        for s in succ(b) {
            visit(s, succ, (&mut *order, &mut *done, &mut *open))?;
        }
        done.insert(b);
        order.push(b);
        Ok(())
    }
    visit(start, &succ, (&mut order, &mut done, &mut open))?;
    order.reverse();
    let wid = widths(f);
    // ordered, so the phis' `ite`s and the guards' `or`s are the same text
    // on every build (the cache, #241 review)
    let mut edges: BTreeMap<(usize, String), T> = BTreeMap::new();
    let mut arrivals = Vec::new();
    for &b in &order {
        let blk = &f.blocks[b];
        let into: Vec<(T, &str)> = edges
            .iter()
            .filter(|((_, to), _)| *to == blk.label)
            .map(|((from, _), g)| (g.clone(), f.blocks[*from].label.as_str()))
            .collect();
        let mut guard = match b == start {
            true => T::Bool(true),
            false => q.define(
                &app(
                    "or",
                    [
                        vec![T::Bool(false)],
                        into.iter().map(|(g, _)| g.clone()).collect(),
                    ]
                    .concat(),
                ),
                S::B,
            ),
        };
        if b != start {
            for p in &blk.phis {
                let v = phi(q, env, &into, &p.incoming, p.width, &wid)?;
                env.insert(p.name.clone(), (v, S::W(p.width)));
            }
        }
        for i in &blk.insts {
            for a in operands(&i.kind) {
                free_if_new(q, env, a, &wid);
            }
            match &i.kind {
                Kind::NoPanic { c, on, .. } => {
                    let c = arg(env, c)?;
                    let ok = app("=", vec![c, T::Num(i128::from(!*on))]);
                    guard = q.define(&app("and", vec![guard, ok]), S::B);
                }
                Kind::Assume(c) => {
                    let ok = app("=", vec![arg(env, c)?, T::Num(1)]);
                    guard = q.define(&app("and", vec![guard, ok]), S::B);
                }
                Kind::Load { .. } | Kind::Store { .. } => {
                    return Err("a run-time load: the integer reading has no data memory".into());
                }
                _ => {
                    let name = i.name.clone().ok_or("an instruction with no name")?;
                    let bv: HashMap<String, V> = env
                        .iter()
                        .map(|(n, (_, s))| {
                            let w = match s {
                                S::W(w) => *w,
                                S::B => 1,
                            };
                            let v = crate::llvm_bv::value(&format!("%{n}"), "false", w);
                            (n.clone(), v)
                        })
                        .collect();
                    let (bits, _poison) = parts(&bv, i)?;
                    let names: HashMap<String, (T, S)> = env
                        .iter()
                        .map(|(n, v)| (format!("%{n}"), v.clone()))
                        .collect();
                    let (t, s) = llvm_int::read(&bits, &names, &mut q.used)
                        .map_err(|e| format!("%{name}: {e}"))?;
                    let v = q.define(&t, s);
                    env.insert(name, (v, s));
                }
            }
        }
        let mut edge = |to: &str, g: T, q: &mut Q| {
            let g = q.define(&g, S::B);
            match to == cut {
                true => arrivals.push((g, b)),
                false => {
                    let key = (b, to.to_string());
                    let g = match edges.remove(&key) {
                        Some(h) => app("or", vec![h, g]),
                        None => g,
                    };
                    drop(edges.insert(key, g))
                }
            }
        };
        match &blk.term {
            Term::Br(l) => edge(l, guard, q),
            Term::CondBr(c, t, e) => {
                free_if_new(q, env, c, &wid);
                let on = app("=", vec![arg(env, c)?, T::Num(1)]);
                edge(t, app("and", vec![guard.clone(), on.clone()]), q);
                edge(e, app("and", vec![guard, app("not", vec![on])]), q);
            }
            Term::Ret(_) | Term::Beyond => {}
        }
    }
    let head = &f.blocks[*index.get(cut).ok_or("no loop header")?];
    arrivals
        .into_iter()
        .map(|(g, from)| {
            let label = &f.blocks[from].label;
            let mut phis = HashMap::new();
            for p in &head.phis {
                let (a, _) = p
                    .incoming
                    .iter()
                    .find(|(_, l)| l == label)
                    .ok_or("no phi entry")?;
                phis.insert(p.name.clone(), arg(env, a)?);
            }
            Ok((g, phis))
        })
        .collect()
}

/// The operands an instruction reads.
fn operands(k: &Kind) -> Vec<&Arg> {
    match k {
        Kind::Bin { a, b, .. } | Kind::Icmp { a, b, .. } => vec![a, b],
        Kind::Select(c, a, b) => vec![c, a, b],
        Kind::Cast { a, .. } | Kind::Freeze(a) | Kind::Assume(a) => vec![a],
        Kind::Intrinsic(_, args) => args.iter().map(|(a, _)| a).collect(),
        Kind::Call(_, args) => args.iter().map(|(_, a)| a).collect(),
        Kind::NoPanic { c, .. } => vec![c],
        Kind::Load { idx, .. } => vec![idx],
        Kind::Store { idx, val, .. } => vec![idx, val],
    }
}

pub(crate) fn free_if_new(
    q: &mut Q,
    env: &mut HashMap<String, (T, S)>,
    a: &Arg,
    wid: &HashMap<String, u32>,
) {
    if let Arg::Local(n) = a
        && !env.contains_key(n)
        && let Some(w) = wid.get(n)
    {
        let v = q.free(*w);
        env.insert(n.clone(), (v, S::W(*w)));
    }
}

/// An operand's number (`undef` and `poison` as `crate::llvm_bv`: 0).
pub(crate) fn arg(env: &HashMap<String, (T, S)>, a: &Arg) -> Result<T, String> {
    match a {
        Arg::Local(n) => env
            .get(n)
            .map(|(t, _)| t.clone())
            .ok_or(format!("%{n} is not defined")),
        Arg::Int(k) => Ok(T::Num(i128::from(*k))),
        Arg::Poison | Arg::Undef => Ok(T::Num(0)),
    }
}

/// A phi's value: the incoming value of the edge the run came by.
fn phi(
    q: &mut Q,
    env: &mut HashMap<String, (T, S)>,
    into: &[(T, &str)],
    incoming: &[(Arg, String)],
    w: u32,
    wid: &HashMap<String, u32>,
) -> Result<T, String> {
    let mut v = T::Num(0);
    for (g, from) in into {
        let (a, _) = incoming
            .iter()
            .find(|(_, l)| l == from)
            .ok_or("no phi entry")?;
        free_if_new(q, env, a, wid);
        v = app("ite", vec![g.clone(), arg(env, a)?, v]);
    }
    Ok(q.define(&v, S::W(w)))
}
