//! The QF_BV meaning of a function read by [`crate::llvm_ir`], after the
//! LLVM Language Reference: each value is a bit-vector of its own width
//! with a poison flag. This is an independent reading: it shares no code
//! with the lifter, which holds every value zero-extended in a 32-bit word
//! and ignores the flags.
//!
//! **Poison.** An instruction is poison when an operand is, and when its
//! flag fails: `nuw`/`nsw` on overflow (`add sub mul shl trunc`), `exact`
//! when a shift drops a set bit, `disjoint` when the operands share a bit,
//! `nneg` on a negative operand, `samesign` when the signs differ; a shift
//! by the width or more; a value outside a `range` attribute. `select` is
//! poison when its condition or the chosen operand is.
//!
//! **Undefined behaviour.** A branch on poison and an `llvm.assume` that
//! is false or poison. These, and parameters outside their `range`, are
//! the [`Reading::pre`] preconditions: on any input that breaks one, LLVM
//! lets the function do anything, so a lifted program may give any word
//! there. Each is a named assertion of the query, never hidden. A poison
//! result is not undefined behaviour: [`Reading::ret_poison`] waives only
//! the result word, which any word refines.
//!
//! **Choices.** `undef` reads as 0, and `freeze` of poison gives the bits
//! its operand computes ignoring poison (wrapped arithmetic, 0 for an
//! oversized shift). Both are legal LLVM refinements (an `undef` use may
//! give any value; `freeze` gives some fixed value), so a program equal to
//! this reading refines the function. Parameters without `noundef` are
//! refused: rustc marks every integer parameter `noundef`.

use crate::llvm_ir::{Arg, Func, Ins, Kind, Range, Term};
use crate::smtlib::{Script, Sort, and, app, eq, extract, ite, lit, not, or, sext, zext};
use std::collections::{BTreeMap, HashMap};

/// A value: its bits and its poison flag.
#[derive(Clone, Debug)]
struct V {
    bits: String,
    poison: String,
    w: u32,
}

/// Why a function is not read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LlvmError {
    /// Its control flow has a cycle (a loop).
    Loop(String),
    /// A block is not reachable from the entry.
    Unreachable(String),
    /// Anything else outside the reading.
    Refused(String),
}

impl From<String> for LlvmError {
    fn from(m: String) -> Self {
        LlvmError::Refused(m)
    }
}

impl std::fmt::Display for LlvmError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LlvmError::Loop(m) | LlvmError::Unreachable(m) | LlvmError::Refused(m) => {
                f.write_str(m)
            }
        }
    }
}

/// The encoded function.
#[derive(Clone, Debug)]
pub struct Reading {
    /// The parameters' constants, each of its own width.
    pub params: Vec<String>,
    /// The result's bits, of width [`Func::ret_width`].
    pub ret: String,
    /// A `Bool` term: the result is poison, so any word refines it.
    pub ret_poison: String,
    /// The preconditions: each a name and a `Bool` term.
    pub pre: Vec<(String, String)>,
}

/// Encode `f`, declaring its parameters as `<prefix>0`, `<prefix>1`, ...
pub fn encode(s: &mut Script, f: &Func, prefix: &str) -> Result<Reading, LlvmError> {
    let mut env: HashMap<String, V> = HashMap::new();
    let mut pre = Vec::new();
    let mut params = Vec::new();
    for (i, p) in f.params.iter().enumerate() {
        if !p.noundef {
            return Err(format!("parameter %{} is not noundef", p.name).into());
        }
        let x = s.declare(&format!("{prefix}{i}"), Sort::Bv(p.width));
        if let Some(r) = p.range {
            pre.push((format!("pre_range_{prefix}{i}"), within(&x, p.width, r)));
        }
        env.insert(p.name.clone(), value(&x, "false", p.width));
        params.push(x);
    }
    let order = order(f)?;
    // the guard of each edge (from, to)
    // ordered, so the query text is the same on every run
    let mut edges: BTreeMap<(&str, &str), String> = BTreeMap::new();
    let mut rets: Vec<(String, V)> = Vec::new();
    for &b in &order {
        let blk = &f.blocks[b];
        let into: Vec<String> = edges
            .iter()
            .filter(|((_, to), _)| *to == blk.label)
            .map(|(_, g)| g.clone())
            .collect();
        let g = match b {
            0 => "true".to_string(),
            _ => s.define("lg", Sort::Bool, &or(&into)),
        };
        for p in &blk.phis {
            let mut bits = lit(p.width, 0);
            let mut poison = "true".to_string();
            for (a, from) in &p.incoming {
                let e = edges
                    .get(&(from.as_str(), blk.label.as_str()))
                    .ok_or(format!("phi %{} names %{from}, not a predecessor", p.name))?;
                let v = operand(&env, a, p.width)?;
                bits = ite(e, &v.bits, &bits);
                poison = ite(e, &v.poison, &poison);
            }
            let v = define(s, &bits, &poison, p.width);
            env.insert(p.name.clone(), v);
        }
        for i in &blk.insts {
            if let Kind::Assume(a) = &i.kind {
                let c = operand(&env, a, 1)?;
                let broken = or(&[c.poison.clone(), eq(&c.bits, &lit(1, 0))]);
                pre.push((
                    format!("pre_assume_{}", pre.len()),
                    not(&and(&[g.clone(), broken])),
                ));
                continue;
            }
            let v = inst(s, &env, i)?;
            if let Some(n) = &i.name {
                env.insert(n.clone(), v);
            }
        }
        match &blk.term {
            Term::Ret(a) => rets.push((g.clone(), operand(&env, a, f.ret_width)?)),
            Term::Br(l) => {
                edges.insert((&blk.label, l), g.clone());
            }
            Term::CondBr(c, t, e) => {
                let c = operand(&env, c, 1)?;
                let on = eq(&c.bits, &lit(1, 1));
                let name = format!("pre_branch_{}", pre.len());
                pre.push((name, not(&and(&[g.clone(), c.poison.clone()]))));
                let gt = s.define("eg", Sort::Bool, &and(&[g.clone(), on.clone()]));
                let ge = s.define("eg", Sort::Bool, &and(&[g.clone(), not(&on)]));
                match t == e {
                    true => drop(edges.insert((&blk.label, t), g.clone())),
                    false => {
                        edges.insert((&blk.label, t), gt);
                        edges.insert((&blk.label, e), ge);
                    }
                }
            }
        }
    }
    let (mut bits, mut poison) = (lit(f.ret_width, 0), "true".to_string());
    for (g, v) in rets.iter().rev() {
        bits = ite(g, &v.bits, &bits);
        poison = ite(g, &v.poison, &poison);
    }
    if let Some(r) = f.ret_range {
        poison = or(&[poison, not(&within(&bits, f.ret_width, r))]);
    }
    let ret = s.define("ret", Sort::Bv(f.ret_width), &bits);
    let ret_poison = s.define("ret_poison", Sort::Bool, &poison);
    Ok(Reading {
        params,
        ret,
        ret_poison,
        pre,
    })
}

/// The blocks in an order where every edge goes forward; an error on a
/// cycle (a loop).
fn order(f: &Func) -> Result<Vec<usize>, LlvmError> {
    let index: HashMap<&str, usize> = f
        .blocks
        .iter()
        .enumerate()
        .map(|(i, b)| (b.label.as_str(), i))
        .collect();
    let succs = |b: usize| -> Result<Vec<usize>, String> {
        let ls: Vec<&String> = match &f.blocks[b].term {
            Term::Br(l) => vec![l],
            Term::CondBr(_, t, e) => vec![t, e],
            Term::Ret(_) => vec![],
        };
        ls.iter()
            .map(|l| {
                index
                    .get(l.as_str())
                    .copied()
                    .ok_or(format!("no block %{l}"))
            })
            .collect()
    };
    let mut seen = vec![false; f.blocks.len()];
    let mut stack = vec![0usize];
    while let Some(b) = stack.pop() {
        if !std::mem::replace(&mut seen[b], true) {
            stack.extend(succs(b)?);
        }
    }
    if let Some(b) = seen.iter().position(|r| !r) {
        return Err(LlvmError::Unreachable(format!(
            "@{}: block %{} is not reachable from the entry",
            f.name, f.blocks[b].label
        )));
    }
    let mut indeg = vec![0usize; f.blocks.len()];
    for b in 0..f.blocks.len() {
        for t in succs(b)? {
            indeg[t] += 1;
        }
    }
    let (mut ready, mut out) = (vec![0usize], Vec::new());
    if indeg[0] != 0 {
        return Err(LlvmError::Loop(format!(
            "@{}: the entry block has predecessors (a loop)",
            f.name
        )));
    }
    while let Some(b) = ready.pop() {
        out.push(b);
        for t in succs(b)? {
            indeg[t] -= 1;
            if indeg[t] == 0 {
                ready.push(t);
            }
        }
    }
    match out.len() == f.blocks.len() {
        true => Ok(out),
        false => Err(LlvmError::Loop(format!(
            "@{} has a cycle (a loop): slice 1 encodes loop-free code only",
            f.name
        ))),
    }
}

fn value(bits: &str, poison: &str, w: u32) -> V {
    V {
        bits: bits.to_string(),
        poison: poison.to_string(),
        w,
    }
}

fn define(s: &mut Script, bits: &str, poison: &str, w: u32) -> V {
    let b = s.define("lb", Sort::Bv(w), bits);
    let p = match poison {
        "true" | "false" => poison.to_string(),
        _ => s.define("lp", Sort::Bool, poison),
    };
    value(&b, &p, w)
}

/// `x` lies in the wrapping half-open range `r` of width-`w` patterns.
fn within(x: &str, w: u32, r: Range) -> String {
    let (lo, hi) = (lit(w, r.lo), lit(w, r.hi));
    // x - lo < hi - lo, all modulo 2^w (LLVM ConstantRange)
    app(
        "bvult",
        &[&app("bvsub", &[x, &lo]), &app("bvsub", &[&hi, &lo])],
    )
}

fn operand(env: &HashMap<String, V>, a: &Arg, w: u32) -> Result<V, String> {
    let v = match a {
        Arg::Local(n) => env.get(n).cloned().ok_or(format!("%{n} is not defined"))?,
        Arg::Int(k) => value(&lit(w, *k), "false", w),
        Arg::Poison => value(&lit(w, 0), "true", w),
        Arg::Undef => value(&lit(w, 0), "false", w),
    };
    match v.w == w {
        true => Ok(v),
        false => Err(format!("{a:?} has width {}, not {w}", v.w)),
    }
}

fn any_poison(vs: &[&V]) -> String {
    or(&vs.iter().map(|v| v.poison.clone()).collect::<Vec<_>>())
}

fn inst(s: &mut Script, env: &HashMap<String, V>, i: &Ins) -> Result<V, String> {
    let w = i.width;
    let (bits, poison) = match &i.kind {
        Kind::Bin { op, flags, a, b } => {
            let (a, b) = (operand(env, a, w)?, operand(env, b, w)?);
            let (bits, fail) = crate::llvm_ops::bin(op, flags, &a.bits, &b.bits, w)?;
            (bits, or(&[any_poison(&[&a, &b]), fail]))
        }
        Kind::Icmp {
            pred,
            samesign,
            w: aw,
            a,
            b,
        } => {
            let (a, b) = (operand(env, a, *aw)?, operand(env, b, *aw)?);
            let c = crate::llvm_ops::icmp(pred, &a.bits, &b.bits)?;
            let mut p = vec![any_poison(&[&a, &b])];
            if *samesign {
                let sign = |x: &str| extract(aw - 1, aw - 1, x);
                p.push(not(&eq(&sign(&a.bits), &sign(&b.bits))));
            }
            (ite(&c, &lit(1, 1), &lit(1, 0)), or(&p))
        }
        Kind::Select(c, a, b) => {
            let c = operand(env, c, 1)?;
            let (a, b) = (operand(env, a, w)?, operand(env, b, w)?);
            let on = eq(&c.bits, &lit(1, 1));
            let p = or(&[c.poison.clone(), ite(&on, &a.poison, &b.poison)]);
            (ite(&on, &a.bits, &b.bits), p)
        }
        Kind::Cast { op, flags, from, a } => {
            let a = operand(env, a, *from)?;
            let (bits, fail) = cast(op, flags, &a.bits, *from, w)?;
            (bits, or(&[a.poison.clone(), fail]))
        }
        Kind::Freeze(a) => (operand(env, a, w)?.bits, "false".to_string()),
        Kind::Intrinsic(name, args) => {
            let vs = args
                .iter()
                .map(|(a, _)| operand(env, a, w))
                .collect::<Result<Vec<_>, _>>()?;
            let mut p: Vec<String> = vs.iter().map(|v| v.poison.clone()).collect();
            for ((_, r), v) in args.iter().zip(&vs) {
                if let Some(r) = r {
                    p.push(not(&within(&v.bits, w, *r)));
                }
            }
            let bits: Vec<&str> = vs.iter().map(|v| v.bits.as_str()).collect();
            (crate::llvm_ops::intrinsic(name, &bits, w)?, or(&p))
        }
        Kind::Assume(_) => return Err("llvm.assume has no value".to_string()),
    };
    Ok(define(s, &bits, &poison, w))
}

/// A cast's bits and the condition under which its flags make it poison.
fn cast(
    op: &str,
    flags: &[String],
    a: &str,
    from: u32,
    to: u32,
) -> Result<(String, String), String> {
    let has = |f: &str| flags.iter().any(|x| x == f);
    let neg = eq(&extract(from - 1, from - 1, a), &lit(1, 1));
    match op {
        "zext" if to > from => Ok((
            zext(to - from, a),
            if has("nneg") { neg } else { "false".into() },
        )),
        "sext" if to > from => Ok((sext(to - from, a), "false".into())),
        "trunc" if to < from => {
            let t = extract(to - 1, 0, a);
            let mut fail = Vec::new();
            if has("nuw") {
                fail.push(not(&eq(&zext(from - to, &t), a)));
            }
            if has("nsw") {
                fail.push(not(&eq(&sext(from - to, &t), a)));
            }
            Ok((t, or(&fail)))
        }
        _ => Err(format!("cast `{op}` from i{from} to i{to}")),
    }
}
