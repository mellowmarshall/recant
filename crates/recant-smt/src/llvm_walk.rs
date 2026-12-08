//! The control flow of a function read by [`crate::llvm_ir`], in QF_BV:
//! the whole function from its entry ([`encode`]), or one segment of it
//! between cut points ([`walk`], for the `lift-sim` certificate). Each
//! value's meaning, poison included, is [`crate::llvm_bv`]'s.
//!
//! The blocks are visited in a topological order, each with a guard: the
//! condition under which the run reaches it (the entry's is true). A
//! conditional branch splits the guard on its condition, whose poison is
//! undefined behaviour (a precondition, as in [`crate::llvm_bv`]); a phi is
//! the incoming value of the edge the run came by, an `ite` on the edges'
//! guards.
//!
//! **Segments.** A segment starts at a block with given values (a loop
//! header: its phis and the values the code reads from before it are free
//! words) and follows the control flow until it reaches a cut block (a
//! loop header, its own included: the back edge) or a `ret`. An edge into
//! a cut block is an arrival: its guard, and the values there, with the
//! cut block's phis given their incoming values for that edge. Between cut
//! points the code has no cycle, so the segment is exact; a cycle that no
//! cut point breaks is refused.

use crate::llvm_bv::{LlvmError, V, define, inst, operand, value, within};
use crate::llvm_ir::{Func, Ins, Kind, Term};
use crate::llvm_store::{self as store, Mem};
use crate::smtlib::{Script, Sort, and, eq, ite, lit, not, or};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// The encoded function.
#[derive(Clone, Debug)]
pub struct Reading {
    /// The parameters' constants, each of its own width.
    pub params: Vec<String>,
    /// Each result word's bits, of its width in [`Func::rets`].
    pub rets: Vec<String>,
    /// Each result word's `Bool` term: the word is poison, so any word
    /// refines it.
    pub ret_poison: Vec<String>,
    /// The preconditions: each a name and a `Bool` term.
    pub pre: Vec<(String, String)>,
    /// A `Bool` term: the run goes past the last iteration of a loop the
    /// checker unrolled ([`Term::Beyond`]); a lift certificate claims it
    /// false.
    pub beyond: String,
    /// A `Bool` term: the run takes a guarded panic (`crate::llvm_panic`).
    /// A precondition `pre_*panic_*` excludes it, and a lift certificate
    /// claims it false too, so a lost precondition is refuted.
    pub panic: String,
    /// A `Bool` term: the run reaches a run-time load
    /// ([`Kind::Load`]) whose index is poison or not below its array's
    /// length. No precondition excludes it: the lift certificate claims
    /// it false, which proves each index's bound.
    pub oob: String,
}

/// Encode `f`, declaring its parameters as `<prefix>0`, `<prefix>1`, ...
/// With a run-time store, its own memory carries no poison
/// (`crate::llvm_store`).
pub fn encode(s: &mut Script, f: &Func, prefix: &str) -> Result<Reading, LlvmError> {
    reading(s, f, prefix, false)
}

/// Encode `f` as [`encode`] does, with the poison of each word of its own
/// memory (`crate::llvm_store`, #443): the whole-run reading of the `lift`
/// certificate. The same text as [`encode`]'s without a run-time store.
pub fn encode_poison(s: &mut Script, f: &Func, prefix: &str) -> Result<Reading, LlvmError> {
    reading(s, f, prefix, true)
}

/// Parameter bindings, preconditions, and declared SMT-LIB names from [`params`].
pub(crate) type Params = (HashMap<String, V>, Vec<(String, String)>, Vec<String>);

/// Declare `f`'s parameters as `<prefix>0`, `<prefix>1`, ... with their
/// slice and range preconditions.
pub(crate) fn params(s: &mut Script, f: &Func, prefix: &str) -> Result<Params, LlvmError> {
    let mut env: HashMap<String, V> = HashMap::new();
    let mut pre = Vec::new();
    let mut names = Vec::new();
    for (i, p) in f.params.iter().enumerate() {
        if !p.noundef {
            return Err(format!("parameter %{} is not noundef", p.name).into());
        }
        let x = s.declare(&format!("{prefix}{i}"), Sort::Bv(p.width));
        if let Some(sl) = f.slices.iter().find(|sl| sl.len == p.name) {
            pre.push((
                format!("pre_slice_{prefix}{i}"),
                crate::smtlib::app("bvule", &[&x, &lit(p.width, u64::from(sl.capacity))]),
            ));
        }
        if let Some(r) = p.range {
            pre.push((format!("pre_range_{prefix}{i}"), within(&x, p.width, r)));
        }
        env.insert(p.name.clone(), value(&x, "false", p.width));
        names.push(x);
    }
    Ok((env, pre, names))
}

fn reading(s: &mut Script, f: &Func, prefix: &str, poison: bool) -> Result<Reading, LlvmError> {
    // each callee's function, uninterpreted (`crate::llvm_scall`)
    crate::llvm_scall::declare(s, f);
    let (env, mut pre, params) = params(s, f, prefix)?;
    let reached = reach(f, 0, &BTreeSet::new())?;
    if let Some(b) = (0..f.blocks.len()).find(|b| !reached.contains(b)) {
        return Err(LlvmError::Unreachable(format!(
            "@{}: block %{} is not reachable from the entry",
            f.name, f.blocks[b].label
        )));
    }
    let first = match f.memory.as_ref().filter(|m| poison && m.written()) {
        Some(m) => Some(store::initial(m, &env, true)?),
        None => None,
    };
    let w = walk(s, f, "", (0, env, first), &BTreeSet::new())?;
    pre.extend(w.pre);
    let (mut rets, mut ret_poison) = (Vec::new(), Vec::new());
    // the result words are the returned words, then every stored word;
    // a `range` on the return makes only the returned value poison, never
    // a word in memory (#443's review)
    let stored = f
        .memory
        .as_ref()
        .map_or(0, |m| m.words.iter().filter(|w| w.stored).count());
    let returned = f.rets.len() - stored;
    for (j, rw) in f.rets.iter().enumerate() {
        let (mut bits, mut poison) = (lit(*rw, 0), "true".to_string());
        for (g, v, _) in w.rets.iter().rev() {
            bits = ite(g, &v[j].bits, &bits);
            poison = ite(g, &v[j].poison, &poison);
        }
        if let Some(r) = f.ret_range.filter(|_| j < returned) {
            poison = or(&[poison, not(&within(&bits, *rw, r))]);
        }
        rets.push(s.define("ret", Sort::Bv(*rw), &bits));
        ret_poison.push(s.define("ret_poison", Sort::Bool, &poison));
    }
    let beyond = s.define("beyond", Sort::Bool, &or(&w.beyond));
    let panic = s.define("panic", Sort::Bool, &or(&w.panics));
    // defined only with a run-time load, so every other query's text is
    // as before
    let oob = match w.oob.is_empty() {
        true => "false".to_string(),
        false => s.define("oob", Sort::Bool, &or(&w.oob)),
    };
    Ok(Reading {
        params,
        rets,
        ret_poison,
        pre,
        beyond,
        panic,
        oob,
    })
}

/// A run of a segment that reaches a cut block.
#[derive(Clone, Debug)]
pub(crate) struct Arrival {
    /// The cut block's index.
    pub(crate) block: usize,
    /// It came by the edge from the cut block itself (a loop's back edge).
    pub(crate) back: bool,
    /// The `Bool` that the run takes this edge.
    pub(crate) guard: String,
    /// The values there: every value the segment knows, and the cut
    /// block's phis for this edge.
    pub(crate) env: HashMap<String, V>,
    /// The function's own memory there, with a run-time store
    /// (`crate::llvm_store`; #423).
    pub(crate) mem: Option<Mem>,
}

/// The encoded segment.
#[derive(Clone, Debug)]
pub(crate) struct Walked {
    /// Its runs that reach a cut block, one per edge.
    pub(crate) arrivals: Vec<Arrival>,
    /// Its runs that return: the guard, the result words, and the guards of the
    /// edges into the returning block (none for the segment's first block),
    /// which split the guard.
    pub(crate) rets: Vec<(String, Vec<V>, Vec<String>)>,
    /// Its preconditions: each a name and a `Bool` term.
    pub(crate) pre: Vec<(String, String)>,
    /// The guards of its runs that go past an unrolled loop's last
    /// iteration ([`Term::Beyond`]).
    pub(crate) beyond: Vec<String>,
    /// The guards of its runs that take a guarded panic
    /// ([`Kind::NoPanic`]).
    pub(crate) panics: Vec<String>,
    /// The guards of its runs that reach a run-time load out of its
    /// array ([`Reading::oob`]).
    pub(crate) oob: Vec<String>,
}

/// The successors of block `b` of `f`.
fn succs(f: &Func, b: usize) -> Result<Vec<usize>, LlvmError> {
    let ls: Vec<&String> = match &f.blocks[b].term {
        Term::Br(l) => vec![l],
        Term::CondBr(_, t, e) => vec![t, e],
        Term::Ret(_) | Term::Beyond => vec![],
    };
    ls.iter()
        .map(|l| {
            f.blocks
                .iter()
                .position(|x| &x.label == *l)
                .ok_or_else(|| LlvmError::Refused(format!("no block %{l}")))
        })
        .collect()
}

/// The blocks a segment from `start` runs: `start`, and every block it
/// reaches without entering a cut block.
fn reach(f: &Func, start: usize, cuts: &BTreeSet<usize>) -> Result<BTreeSet<usize>, LlvmError> {
    let (mut seen, mut stack) = (BTreeSet::new(), vec![start]);
    while let Some(b) = stack.pop() {
        if seen.insert(b) {
            for t in succs(f, b)? {
                if !cuts.contains(&t) {
                    stack.push(t);
                }
            }
        }
    }
    Ok(seen)
}

/// The blocks of the segment from `start` in a topological order.
fn order(f: &Func, start: usize, cuts: &BTreeSet<usize>) -> Result<Vec<usize>, LlvmError> {
    let reached = reach(f, start, cuts)?;
    let mut indeg: BTreeMap<usize, usize> = reached.iter().map(|b| (*b, 0)).collect();
    for &b in &reached {
        for t in succs(f, b)? {
            if let Some(d) = indeg.get_mut(&t).filter(|_| !cuts.contains(&t)) {
                *d += 1;
            }
        }
    }
    if indeg.get(&start) != Some(&0) {
        return Err(LlvmError::Loop(format!(
            "@{}: the segment's first block has predecessors in it (a loop)",
            f.name
        )));
    }
    let (mut ready, mut out) = (vec![start], Vec::new());
    while let Some(b) = ready.pop() {
        out.push(b);
        for t in succs(f, b)? {
            if let Some(d) = indeg.get_mut(&t).filter(|_| !cuts.contains(&t)) {
                *d -= 1;
                if *d == 0 {
                    ready.push(t);
                }
            }
        }
    }
    match out.len() == reached.len() {
        true => Ok(out),
        false => Err(LlvmError::Loop(format!(
            "@{} has a cycle (a loop) that no cut point breaks",
            f.name
        ))),
    }
}

/// Encode the segment of `f` from block `start` with the values `env`
/// (the start block's phis among them) to the cut blocks `cuts` or a
/// `ret`; its preconditions are named `pre_<tag>...`. With a run-time
/// store, the function's own memory at `start` is `first`, or, from the
/// entry, [`store::initial`].
pub(crate) fn walk(
    s: &mut Script,
    f: &Func,
    tag: &str,
    from: (usize, HashMap<String, V>, Option<Mem>),
    cuts: &BTreeSet<usize>,
) -> Result<Walked, LlvmError> {
    walk_mode(s, f, tag, from, (cuts, false))
}

pub(crate) fn walk_mode(
    s: &mut Script,
    f: &Func,
    tag: &str,
    (start, mut env, mut first): (usize, HashMap<String, V>, Option<Mem>),
    (cuts, include_panics): (&BTreeSet<usize>, bool),
) -> Result<Walked, LlvmError> {
    let order = order(f, start, cuts)?;
    let mut pre = Vec::new();
    // the guard of each edge (from, to); ordered, so the query text is the
    // same on every run
    let mut edges: BTreeMap<(usize, usize), String> = BTreeMap::new();
    let mut rets: Vec<(String, Vec<V>, Vec<String>)> = Vec::new();
    let mut beyond = Vec::new();
    let mut panics = Vec::new();
    let mut oob = Vec::new();
    // the function's own memory at each block's end, with a run-time
    // store (`crate::llvm_store`); none without one, so every other
    // query's text is as before
    let written = f.memory.as_ref().filter(|m| m.written());
    if written.is_some() && start != 0 && first.is_none() {
        return Err(LlvmError::Refused(format!(
            "@{}: a store at a run-time index in a segment from a cut point with no memory there",
            f.name
        )));
    }
    let mut mems: BTreeMap<usize, Mem> = BTreeMap::new();
    for &b in &order {
        let blk = &f.blocks[b];
        let into: Vec<String> = edges
            .iter()
            .filter(|((_, to), _)| *to == b)
            .map(|(_, g)| g.clone())
            .collect();
        let mut g = match b == start {
            true => "true".to_string(),
            false => s.define("lg", Sort::Bool, &or(&into)),
        };
        let mut mem = match written {
            Some(m) if b == start => match first.take() {
                Some(at) => Some(at),
                None => Some(store::initial(m, &env, false)?),
            },
            Some(_) => {
                let ins: Vec<(String, Mem)> = edges
                    .iter()
                    .filter(|((_, to), _)| *to == b)
                    .filter_map(|((from, _), g)| Some((g.clone(), mems.get(from)?.clone())))
                    .collect();
                Some(store::join(s, &ins)?)
            }
            None => None,
        };
        if b != start {
            for p in &blk.phis {
                let (mut bits, mut poison) = (lit(p.width, 0), "true".to_string());
                for (a, from) in &p.incoming {
                    let x = block(f, from).ok_or_else(|| format!("no block %{from}"))?;
                    let Some(e) = edges.get(&(x, b)) else {
                        // an edge from a block the segment does not run is
                        // not taken; from one it runs, it must exist
                        match order.contains(&x) {
                            true => {
                                return Err(format!(
                                    "phi %{} names %{from}, not a predecessor",
                                    p.name
                                )
                                .into());
                            }
                            false => continue,
                        }
                    };
                    let v = operand(&env, a, p.width)?;
                    bits = ite(e, &v.bits, &bits);
                    poison = ite(e, &v.poison, &poison);
                }
                let v = define(s, &bits, &poison, p.width);
                env.insert(p.name.clone(), v);
            }
        }
        for i in &blk.insts {
            if let Kind::Assume(a) = &i.kind {
                let c = operand(&env, a, 1)?;
                let broken = or(&[c.poison.clone(), eq(&c.bits, &lit(1, 0))]);
                pre.push((
                    format!("pre_{tag}assume_{}", pre.len()),
                    not(&and(&[g.clone(), broken])),
                ));
                continue;
            }
            if let Kind::NoPanic { c, on, .. } = &i.kind {
                // the run panics where the block runs and `c` is `on`: a
                // precondition by name, and a guard the claims exclude
                let c = operand(&env, c, 1)?;
                let taken = s.define(
                    "panics",
                    Sort::Bool,
                    &and(&[g.clone(), eq(&c.bits, &lit(1, u64::from(*on)))]),
                );
                // a poison condition is a branch on poison: undefined
                // behaviour, excluded by the same precondition
                let poison = and(&[g.clone(), c.poison]);
                if include_panics {
                    pre.push((format!("pre_{tag}branch_{}", pre.len()), not(&poison)));
                    g = s.define("live", Sort::Bool, &and(&[g, not(&taken)]));
                } else {
                    let broken = or(&[taken.clone(), poison]);
                    pre.push((format!("pre_{tag}panic_{}", pre.len()), not(&broken)));
                }
                panics.push(taken);
                continue;
            }
            if let Kind::Call(callee, args) = &i.kind
                && crate::llvm_scall::guarded(f, callee)
            {
                let (panic, poison) = crate::llvm_bv::call_panic(&env, callee, args)?;
                pre.push((
                    format!("pre_{tag}call_{}", pre.len()),
                    not(&and(&[g.clone(), poison])),
                ));
                let taken = s.define("panics", Sort::Bool, &and(&[g.clone(), panic]));
                if !include_panics {
                    pre.push((format!("pre_{tag}panic_{}", pre.len()), not(&taken)));
                }
                g = s.define("live", Sort::Bool, &and(&[g, not(&taken)]));
                panics.push(taken);
            }
            if let Kind::Bin { op, b, .. } = &i.kind
                && (op == "udiv" || op == "urem")
            {
                // division by zero, or by poison (which may be zero), is
                // undefined behaviour where the block runs
                let d = operand(&env, b, i.width)?;
                let zero = or(&[d.poison.clone(), eq(&d.bits, &lit(i.width, 0))]);
                pre.push((
                    format!("pre_{tag}divide_{}", pre.len()),
                    not(&and(&[g.clone(), zero])),
                ));
            }
            if let Kind::Load {
                array,
                off,
                len,
                idx,
                from,
                ..
            }
            | Kind::Store {
                array,
                off,
                len,
                idx,
                from,
                ..
            } = &i.kind
            {
                let x = operand(&env, idx, *from)?;
                let slice_info = f.memory.as_ref().and_then(|m| {
                    let a = &m.arrays[*array];
                    let sl = f.slices.iter().find(|sl| sl.ptr == a.name)?;
                    let wpe = a.len().checked_div(sl.capacity).unwrap_or(1).max(1);
                    Some((sl.len.as_str(), wpe))
                });
                let past = match slice_info {
                    None => crate::smtlib::app(
                        "bvuge",
                        &[
                            &crate::smtlib::zext(32 - from, &x.bits),
                            &lit(32, u64::from(*len)),
                        ],
                    ),
                    Some((slen_name, wpe)) => {
                        let slen = env.get(slen_name).ok_or_else(|| {
                            LlvmError::Refused(format!("slice length %{slen_name} is not in scope"))
                        })?;
                        let x64 = if *from < 64 {
                            crate::smtlib::zext(64 - from, &x.bits)
                        } else {
                            x.bits.clone()
                        };
                        let at64 = crate::smtlib::app("bvadd", &[&x64, &lit(64, u64::from(*off))]);
                        // the length is a `usize` of the target's width
                        // (#511): `i32` on RV32IM, widened to compare
                        let sw = f
                            .params
                            .iter()
                            .find(|p| p.name == *slen_name)
                            .map_or(64, |p| p.width);
                        let slen64 = match sw {
                            64 => slen.bits.clone(),
                            w => crate::smtlib::zext(64 - w, &slen.bits),
                        };
                        let slen_words64 = if wpe == 1 {
                            slen64
                        } else if wpe.is_power_of_two() {
                            crate::smtlib::app(
                                "bvshl",
                                &[&slen64, &lit(64, u64::from(wpe.trailing_zeros()))],
                            )
                        } else {
                            crate::smtlib::app("bvmul", &[&slen64, &lit(64, u64::from(wpe))])
                        };
                        or(&[
                            crate::smtlib::app("bvuge", &[&x64, &lit(64, u64::from(*len))]),
                            crate::smtlib::app("bvuge", &[&at64, &slen_words64]),
                        ])
                    }
                };
                oob.push(and(&[g.clone(), or(&[x.poison.clone(), past])]));
            }
            if let Some(m) = &mut mem
                && let Some((name, v)) = access(s, f, &env, m, i)?
            {
                env.extend(name.map(|n| (n, v)));
                continue;
            }
            let v = inst(s, &env, i)?;
            if let Some(n) = &i.name {
                env.insert(n.clone(), v);
            }
        }
        if let Some(m) = &mem {
            mems.insert(b, m.clone());
        }
        let next = succs(f, b)?;
        match &blk.term {
            Term::Ret(xs) => {
                let vs = xs.iter().zip(&f.rets).map(|(a, w)| operand(&env, a, *w));
                let mut vs: Vec<V> = vs.collect::<Result<_, _>>()?;
                if let Some(m) = &mem {
                    vs = store::results(f, vs, m);
                }
                rets.push((g.clone(), vs, into));
            }
            Term::Beyond => beyond.push(g.clone()),
            Term::Br(_) => drop(edges.insert((b, next[0]), g.clone())),
            Term::CondBr(c, _, _) => {
                let c = operand(&env, c, 1)?;
                let on = eq(&c.bits, &lit(1, 1));
                let name = format!("pre_{tag}branch_{}", pre.len());
                pre.push((name, not(&and(&[g.clone(), c.poison.clone()]))));
                let gt = s.define("eg", Sort::Bool, &and(&[g.clone(), on.clone()]));
                let ge = s.define("eg", Sort::Bool, &and(&[g.clone(), not(&on)]));
                match next[0] == next[1] {
                    true => drop(edges.insert((b, next[0]), g.clone())),
                    false => {
                        edges.insert((b, next[0]), gt);
                        edges.insert((b, next[1]), ge);
                    }
                }
            }
        }
    }
    let mut arrivals = Vec::new();
    for ((from, to), g) in edges.iter().filter(|((_, to), _)| cuts.contains(to)) {
        let mut at = env.clone();
        for p in &f.blocks[*to].phis {
            let label = &f.blocks[*from].label;
            let (a, _) = p.incoming.iter().find(|(_, l)| l == label).ok_or_else(|| {
                LlvmError::Refused(format!("phi %{} has no entry for %{label}", p.name))
            })?;
            at.insert(p.name.clone(), operand(&env, a, p.width)?);
        }
        arrivals.push(Arrival {
            block: *to,
            back: from == to,
            guard: g.clone(),
            env: at,
            mem: mems.get(from).cloned(),
        });
    }
    Ok(Walked {
        arrivals,
        rets,
        pre,
        beyond,
        panics,
        oob,
    })
}

/// A run-time access `i` of the function's own memory `m` (with a
/// run-time store, `crate::llvm_store`): a store changes `m` and defines
/// nothing; a load of a written array reads `m`. `None` for any other
/// instruction (a load of an array never written reads the data memory).
fn access(
    s: &mut Script,
    f: &Func,
    env: &HashMap<String, V>,
    m: &mut Mem,
    i: &Ins,
) -> Result<Option<(Option<String>, V)>, LlvmError> {
    let written = |a: &usize| {
        f.memory
            .as_ref()
            .is_some_and(|mem| mem.arrays[*a].shadow.is_some())
    };
    match &i.kind {
        Kind::Store {
            base,
            idx,
            from,
            val,
            ..
        } => {
            let x = operand(env, idx, *from)?;
            let v = operand(env, val, i.width)?;
            *m = store::store(s, m, (*base, &x, *from), &v);
            Ok(Some((None, v)))
        }
        Kind::Load {
            array,
            base,
            idx,
            from,
            ..
        } if written(array) => {
            let x = operand(env, idx, *from)?;
            let v = store::load(m, *base, &x, *from, i.width);
            Ok(Some((i.name.clone(), v)))
        }
        _ => Ok(None),
    }
}

/// The index of block `label` of `f`.
fn block(f: &Func, label: &str) -> Option<usize> {
    f.blocks.iter().position(|b| b.label == label)
}
