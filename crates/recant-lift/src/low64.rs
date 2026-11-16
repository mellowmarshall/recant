//! Low-word `i64` values (#488): a function with no slice parameter may
//! hold `i64` values whose high words no instruction reads.
//!
//! **The form.** Each `i64` value is defined by `zext iK %x to i64`
//! (`K <= 32`) or by `shl i64 %a, %n` (operands such values or constants),
//! and is read only as an operand of such a `shl` or of `trunc i64 %v to
//! iK` (`K <= 32`). The low 32 bits of each of these results depend only
//! on the low 32 bits of its operands, so the 32-bit word holds the low
//! word of each value: `zext` is the word, `trunc` is the word cut to `K`
//! bits, and `shl` is `crate::rules::shift_steps` at `w = 64` (its low
//! word is 0 for an amount from 32 to 63). A 64-bit constant is held as
//! its low word (`crate::parse`).
//!
//! **What is refused.** An `i64` parameter, return word or `phi`, any other
//! `i64` instruction (`add`, `icmp`, `ashr`, `select`, a load or a store,
//! ...), and any loop in a function with an `i64` value (no loop relation
//! states a low-word value) or any array (an `i64` beside arrays is an
//! index, `crate::memory`).
//!
//! **Where it applies.** The parser reads `i64` this way only when its
//! normal reading refuses a function with no slice capacities, and
//! [`check`] then holds (`crate::parse::function_with`): every other
//! function keeps its reading and its refusal. The real program is
//! `quant::rounding_divide_by_pot` (`shl i64 -1, (zext %exponent)` cut to
//! `i32`). recant-smt checks the form again on its own reading
//! (`llvm_low64`) and proves each instance's low word.

use crate::error::Error;
use crate::llvm::{Bin, Function, Op, Operand, Term};
use std::collections::{BTreeSet, HashMap};

/// Refusal `e` with the low-word check's refusal `low` after it.
pub(crate) fn both(e: Error, low: &Error) -> Error {
    match (e, low) {
        (
            Error::Unsupported {
                func,
                line,
                construct,
            },
            Error::Unsupported {
                line: at,
                construct: why,
                ..
            },
        ) => Error::Unsupported {
            func,
            line,
            construct: format!("{construct}; read as low-word `i64` values, line {at}: {why}"),
        },
        (e, _) => e,
    }
}

/// Whether the low-word form holds on `f`: [`Ok`] when `f` has no `i64`
/// value at all.
pub fn check(f: &Function) -> Result<(), Error> {
    let refuse = |line: usize, what: String| Error::Unsupported {
        func: f.name.clone(),
        line,
        construct: format!("{what} (a low-word `i64` value is read only by `shl i64` or `trunc`)"),
    };
    if let Some((n, _)) = f.params.iter().find(|(_, w)| *w > 32) {
        return Err(refuse(f.line, format!("64-bit parameter `%{n}`")));
    }
    if f.rets.iter().any(|w| *w > 32) {
        return Err(refuse(f.line, "a 64-bit return word".into()));
    }
    let mut wide = false;
    for b in &f.blocks {
        if let Some(p) = b.phis.iter().find(|p| p.width > 32) {
            return Err(refuse(b.term_line, format!("64-bit `phi` `%{}`", p.name)));
        }
        for i in &b.insts {
            if i.width <= 32 && i.arg_width <= 32 {
                continue;
            }
            wide = true;
            let ok = match &i.op {
                Op::Zext(_) => i.width == 64 && i.arg_width <= 32,
                Op::Bin(Bin::Shl, _, _) => i.width == 64 && i.arg_width == 64,
                Op::Trunc(_) => i.arg_width == 64 && i.width <= 32,
                _ => false,
            };
            if !ok {
                return Err(refuse(i.line, format!("64-bit instruction `%{}`", i.name)));
            }
        }
    }
    if let Some((line, n)) = misread(f) {
        return Err(refuse(
            line,
            format!("64-bit value `%{n}` read outside `shl i64` or `trunc`"),
        ));
    }
    if wide && cyclic(f) {
        return Err(refuse(
            f.line,
            "a loop in a function with a 64-bit value".into(),
        ));
    }
    if wide && f.memory.is_some() {
        // an `i64` beside arrays is an index (`crate::memory`)
        return Err(refuse(
            f.line,
            "a 64-bit value in a function with arrays".into(),
        ));
    }
    Ok(())
}

/// The first read of a 64-bit value of `f` that is not an operand of a
/// 64-bit `shl` or of a `trunc` from 64 bits: its line and the value. The
/// widths of the reading say so in IR that LLVM accepts; this does not
/// rest on it.
fn misread(f: &Function) -> Option<(usize, String)> {
    let wide: BTreeSet<&str> = f
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .filter(|i| i.width == 64)
        .map(|i| i.name.as_str())
        .collect();
    let read = |o: &Operand| match o {
        Operand::Local(n) if wide.contains(n.as_str()) => Some(n.clone()),
        _ => None,
    };
    for b in &f.blocks {
        for p in &b.phis {
            if let Some(n) = p.incoming.iter().find_map(|(o, _)| read(o)) {
                return Some((b.term_line, n));
            }
        }
        for i in &b.insts {
            let low = match &i.op {
                Op::Bin(Bin::Shl, _, _) => i.width == 64,
                Op::Trunc(_) => i.arg_width == 64,
                _ => false,
            };
            if let (false, Some(n)) = (low, i.op.operands().into_iter().find_map(read)) {
                return Some((i.line, n));
            }
        }
        let term = match &b.term {
            Term::CondBr(c, ..) => vec![c],
            Term::Ret(vs) => vs.iter().collect(),
            Term::Br(_) | Term::Stop => vec![],
        };
        if let Some(n) = term.into_iter().find_map(read) {
            return Some((b.term_line, n));
        }
    }
    None
}

/// Whether a block of `f` reaches itself.
fn cyclic(f: &Function) -> bool {
    let at: HashMap<&str, usize> = f
        .blocks
        .iter()
        .enumerate()
        .map(|(k, b)| (b.label.as_str(), k))
        .collect();
    let succ = |k: usize| -> Vec<usize> {
        f.blocks[k]
            .succs()
            .iter()
            .filter_map(|l| at.get(l).copied())
            .collect()
    };
    (0..f.blocks.len()).any(|start| {
        let mut seen = BTreeSet::new();
        let mut todo = succ(start);
        while let Some(k) = todo.pop() {
            if k == start {
                return true;
            }
            if seen.insert(k) {
                todo.extend(succ(k));
            }
        }
        false
    })
}
