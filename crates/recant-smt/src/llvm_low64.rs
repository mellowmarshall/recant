//! Low-word `i64` values (#488) in the checker's independent LLVM reading.
//!
//! Shares no code with `recant_lift::low64`. Without slice capacities, a
//! function may hold `i64` values whose high words no instruction reads:
//! each is defined by `zext iK to i64` (`K <= 32`) or `shl i64`, and read
//! only by `shl i64` or by `trunc i64 to iK` (`K <= 32`). No `i64`
//! parameter, return word or `phi`, no other `i64` instruction, and no loop
//! and no array (an `i64` beside arrays is an index) in such a function.
//! The lifted word of such a value is claimed to be its low 32 bits
//! ([`Fact::Low`]), and each rule instance is proved against the 64-bit
//! reading (`crate::lift_rules64`); the whole-function certificates read
//! the 64-bit values as they are.

use crate::llvm_ir::{Arg, Func, Ins, Kind, Term};
use std::collections::{BTreeSet, HashMap};

/// The start of each refusal of the low-word form.
pub const REFUSED: &str = "read as low-word `i64` values: ";

/// What the lifted 32-bit word of a 64-bit LLVM value is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fact {
    /// The value itself, at most the bound (a slice's `i64` value, #471).
    Below(u32),
    /// The value's low 32 bits (#488).
    Low,
}

fn wide(i: &Ins) -> bool {
    i.width > 32
        || matches!(
            i.kind,
            Kind::Icmp { w: 33.., .. }
                | Kind::Cast { from: 33.., .. }
                | Kind::Load { from: 33.., .. }
                | Kind::Store { from: 33.., .. }
        )
}

/// The fact of every 64-bit value of `f`, a function with no slice
/// capacities, or the reason the low-word form does not hold.
pub fn facts(f: &Func) -> Result<HashMap<String, Fact>, String> {
    let refuse = |what: String| {
        format!("{REFUSED}{what} (a low-word `i64` value is read only by `shl i64` or `trunc`)")
    };
    if let Some(p) = f.params.iter().find(|p| p.width > 32) {
        return Err(refuse(format!("64-bit parameter `%{}`", p.name)));
    }
    if f.rets.iter().any(|w| *w > 32) {
        return Err(refuse("a 64-bit return word".into()));
    }
    let mut out = HashMap::new();
    for b in &f.blocks {
        if let Some(p) = b.phis.iter().find(|p| p.width > 32) {
            return Err(refuse(format!("64-bit phi `%{}`", p.name)));
        }
        for i in b.insts.iter().filter(|i| wide(i)) {
            let name = i.name.clone().unwrap_or_default();
            let ok = match &i.kind {
                Kind::Cast { op, from, .. } if op == "zext" => i.width == 64 && *from <= 32,
                Kind::Cast { op, from, .. } if op == "trunc" => *from == 64 && i.width <= 32,
                Kind::Bin { op, .. } => op == "shl" && i.width == 64,
                _ => false,
            };
            if !ok || name.is_empty() {
                return Err(refuse(format!("64-bit instruction `%{name}`")));
            }
            if i.width == 64 {
                out.insert(name, Fact::Low);
            }
        }
    }
    if let Some(n) = misread(f, &out) {
        return Err(refuse(format!(
            "64-bit value `%{n}` read outside `shl i64` or `trunc`"
        )));
    }
    if !out.is_empty() && looped(f) {
        return Err(refuse("a loop in a function with a 64-bit value".into()));
    }
    if !out.is_empty() && f.memory.is_some() {
        // an `i64` beside arrays is an index (`crate::llvm_mem`)
        return Err(refuse("a 64-bit value in a function with arrays".into()));
    }
    Ok(out)
}

/// Every operand of `k`.
fn args(k: &Kind) -> Vec<&Arg> {
    match k {
        Kind::Bin { a, b, .. } | Kind::Icmp { a, b, .. } => vec![a, b],
        Kind::Select(c, a, b) => vec![c, a, b],
        Kind::Cast { a, .. } | Kind::Freeze(a) | Kind::Assume(a) => vec![a],
        Kind::NoPanic { c, .. } => vec![c],
        Kind::Intrinsic(_, xs) => xs.iter().map(|(a, _)| a).collect(),
        Kind::Call(_, xs) => xs.iter().map(|(_, a)| a).collect(),
        Kind::Load { idx, .. } => vec![idx],
        Kind::Store { idx, val, .. } => vec![idx, val],
    }
}

/// A 64-bit value of `low` that `f` reads anywhere but as an operand of a
/// 64-bit `shl` or of a `trunc` from 64 bits (the reading's widths say so
/// in IR that LLVM accepts; this does not rest on them).
fn misread(f: &Func, low: &HashMap<String, Fact>) -> Option<String> {
    let read = |a: &Arg| match a {
        Arg::Local(n) if low.contains_key(n) => Some(n.clone()),
        _ => None,
    };
    for b in &f.blocks {
        for p in &b.phis {
            if let Some(n) = p.incoming.iter().find_map(|(a, _)| read(a)) {
                return Some(n);
            }
        }
        for i in &b.insts {
            let taken = match &i.kind {
                Kind::Bin { op, .. } => op == "shl" && i.width == 64,
                Kind::Cast { op, from, .. } => op == "trunc" && *from == 64,
                _ => false,
            };
            if let (false, Some(n)) = (taken, args(&i.kind).into_iter().find_map(read)) {
                return Some(n);
            }
        }
        let term: Vec<&Arg> = match &b.term {
            Term::CondBr(c, ..) => vec![c],
            Term::Ret(vs) => vs.iter().collect(),
            Term::Br(_) | Term::Beyond => vec![],
        };
        if let Some(n) = term.into_iter().find_map(read) {
            return Some(n);
        }
    }
    None
}

fn targets(t: &Term) -> Vec<&str> {
    match t {
        Term::Br(l) => vec![l],
        Term::CondBr(_, a, b) => vec![a, b],
        Term::Ret(_) | Term::Beyond => vec![],
    }
}

/// Whether some block of `f` reaches itself.
fn looped(f: &Func) -> bool {
    let index: HashMap<&str, usize> = f
        .blocks
        .iter()
        .enumerate()
        .map(|(k, b)| (b.label.as_str(), k))
        .collect();
    let next = |k: usize| -> Vec<usize> {
        targets(&f.blocks[k].term)
            .into_iter()
            .filter_map(|l| index.get(l).copied())
            .collect()
    };
    (0..f.blocks.len()).any(|k| {
        let (mut seen, mut todo) = (BTreeSet::new(), next(k));
        while let Some(j) = todo.pop() {
            if j == k {
                return true;
            }
            if seen.insert(j) {
                todo.extend(next(j));
            }
        }
        false
    })
}
