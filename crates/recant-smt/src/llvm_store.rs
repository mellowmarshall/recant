//! The checker's reading of stores at a run-time index (#387, part of
//! #51), written apart from the lifter's (`recant_lift::store`). Trusted
//! code, with [`crate::llvm_mem`].
//!
//! **Which stores.** `store iN %v, ptr %p`, `%p` a pointer at a run-time
//! index as a run-time load's ([`crate::llvm_mem`]): steps of `N / 8`
//! bytes from a constant byte offset into an array parameter (never a
//! constant global), of the array's one width. Such an array is
//! *written*:
//!
//! - every access to it must be at a run-time index: a constant index
//!   into it is refused, because the scalar reading of its words would
//!   not see the stores;
//! - each of its words is a parameter (`<array>@<byte>`, the caller's
//!   word, `noundef` as every word parameter) and a result word (the word
//!   when the function returns), in word order among the other words.
//!
//! **What they mean.** The function's own memory `M`, an SMT array of
//! words ([`Mem`]). At the entry, `M` is the data memory with each word of
//! each written array replaced by its parameter, zero-extended, at the
//! address of its word in the array's shadow ([`initial`]): `M` is the
//! function's own model, so any one-to-one placement reads the same, and
//! the shadow's is the one the lifted program's runs use, so the solver
//! meets the same terms on both sides. A run-time store is `M := store M
//! (base + zext idx) (zext val)` ([`store`]); a run-time load of a written
//! array reads the low `N` bits of `select M (base + zext idx)` ([`load`]);
//! where edges join, `M` is the `ite` over the edges in ([`join`]); a
//! result word is the word of `M` at the return ([`results`]). No address
//! of `M` outside the written arrays is read: every access is inside its
//! array, which the lift certificate claims (its `oob` covers the stores
//! as the loads), never assumes.
//!
//! **Poison, word by word (#443).** In the whole-run reading
//! ([`crate::llvm_walk::encode_poison`], the `lift` certificate's), `M`
//! has a second array beside its words: the poison of each word
//! ([`Mem::poison`], a `Bool` per address). At the entry no word is
//! poison (every word parameter is `noundef`). A store sets the poison of
//! its one word to its value's poison, and so clears it where the value is
//! defined; a load is poison when its index is or when its word is; a
//! result word is poison when its word is, and the claim waives it there,
//! as for any poison result. So the reading waives exactly the words LLVM
//! leaves poison: a single flag for the whole memory, set once any poison
//! value is stored, would waive every later word, words LLVM defines among
//! them, so a wrong program could prove (#412's review). #412 measured the
//! array at rlimit 125,348,239 for the kernel's `lift` as one check; with
//! one check per goal (#423) the cost is in `crates/recant-smt/README.md`.
//!
//! `lift-sim`'s memory at each cut (`crate::sim_lift_mem`) has the same
//! poison array since #459: its begin is [`initial`] with no word poison,
//! a loop's top has no word poison (a defined word refines a poison one),
//! and the claims at an
//! arrival and at the end waive the words LLVM leaves poison. The lemma
//! of a read-modify-write (`crate::lift_rmw`) states its own poison, and
//! the bound of the unrolled loops (`crate::llvm_walk::encode`) claims no
//! word: there the memory carries none, and a word stored from a poison
//! value reads as that value's bits, so a load of it is poison only when
//! its index is. LLVM would let such a word be any value, so a claim
//! there asks more than LLVM does, never less. The structural check
//! (`crate::lift_store`) tracks poison word by word.
//!
//! **The layout** (`crate::lift_mem` checks the lifter's): each written
//! array has a shadow of its words after all the arrays, in array order,
//! and `msize` counts them ([`shadows`]). The lifted program does its work
//! on the shadow (`recant_lift::store`). The whole-run claim needs nothing
//! else of it: whatever the shadow holds at the start, the lifted program
//! must give it back (the claim that the memory ends unchanged).

use crate::llvm_bv::{V, operand, value};
use crate::llvm_ir::{Arg, Func};
use crate::llvm_mem::{Array, DATA, Memory};
use crate::smtlib::{Script, Sort, app, ite, lit, or, zext};
use std::collections::HashMap;

/// The function's own memory on one path: an SMT array of words (the
/// module documentation).
#[derive(Clone, Debug)]
pub(crate) struct Mem {
    /// Its words.
    pub(crate) bits: String,
    /// The poison of each word ([`Sort::Flags`]), in the whole-run
    /// reading; `None` where the memory carries none (the module
    /// documentation).
    pub(crate) poison: Option<String>,
}

/// No word poison: the poison of the memory at the entry.
pub(crate) const DEFINED: &str = "((as const (Array (_ BitVec 32) Bool)) false)";

/// Give each written array (`written`) its shadow, from data word `base`
/// on, in array order; refuse one that a constant index (`fixed`) also
/// reaches. The data memory's size.
pub(crate) fn shadows(
    arrays: &mut [Array],
    written: &[usize],
    fixed: &[usize],
    mut base: u32,
) -> Result<u32, String> {
    for (k, a) in arrays.iter_mut().enumerate() {
        if !written.contains(&k) {
            continue;
        }
        if fixed.contains(&k) {
            return Err(format!(
                "`%{}` at a constant index and stored at a run-time index (#387: one or the other)",
                a.name
            ));
        }
        a.shadow = Some(base);
        base = base
            .checked_add(a.len())
            .ok_or("data memory reaches 2^32 words")?;
    }
    Ok(base)
}

/// Add every word of each written array to the stored words (array and
/// byte offset), in word order.
pub(crate) fn words(arrays: &[Array], stored: &mut Vec<(usize, u32, u32)>) {
    for (k, a) in arrays.iter().enumerate() {
        if a.shadow.is_some() {
            let size = a.width / 8;
            stored.extend((0..a.bytes / size).map(|i| (k, i * size, a.width)));
        }
    }
    stored.sort_unstable();
}

/// The result widths of a function whose returns give `rets` (the
/// returned words, then the words stored at a constant index): the
/// returned words, then every stored word's width in word order.
pub(crate) fn widths(m: &Memory, rets: Vec<u32>) -> Vec<u32> {
    let mut out = rets;
    out.truncate(returned(m, out.len()));
    for w in m.words.iter().filter(|w| w.stored) {
        out.push(w.width);
    }
    out
}

/// How many of a return's `n` operands are returned words, not words
/// stored at a constant index.
fn returned(m: &Memory, n: usize) -> usize {
    let fixed = m
        .words
        .iter()
        .filter(|w| w.stored && m.arrays[w.array].shadow.is_none());
    n - fixed.count()
}

/// The memory at the entry: [`DATA`] with each word of each written array
/// its parameter (in `env`, named `<array>@<byte>`), zero-extended; with
/// `poison`, no word poison.
pub(crate) fn initial(m: &Memory, env: &HashMap<String, V>, poison: bool) -> Result<Mem, String> {
    let mut term = DATA.to_string();
    for w in m
        .words
        .iter()
        .filter(|w| m.arrays[w.array].shadow.is_some())
    {
        let a = &m.arrays[w.array];
        let name = format!("{}@{}", a.name, w.index * (a.width / 8));
        let p = operand(env, &Arg::Local(name), a.width)?;
        let addr = lit(32, u64::from(shadowed(m, w)));
        term = app("store", &[&term, &addr, &zext(32 - a.width, &p.bits)]);
    }
    Ok(Mem {
        bits: term,
        poison: poison.then(|| DEFINED.to_string()),
    })
}

/// The address of word `w` of a written array in the function's own
/// memory: its word of the array's shadow.
fn shadowed(m: &Memory, w: &crate::llvm_mem::Word) -> u32 {
    m.arrays[w.array].shadow.unwrap_or(m.arrays[w.array].base) + w.index
}

/// The address `base + zext(x)` of an index `x` of width `from`.
pub(crate) fn address(base: u32, x: &V, from: u32) -> String {
    app(
        "bvadd",
        &[&lit(32, u64::from(base)), &zext(32 - from, &x.bits)],
    )
}

/// A run-time load of width `w` of a written array from `m`: the low `w`
/// bits of the word, poison with the index or with the word (the module
/// documentation).
pub(crate) fn load(m: &Mem, base: u32, x: &V, from: u32, w: u32) -> V {
    let at = address(base, x, from);
    let word = app("select", &[&m.bits, &at]);
    let bits = match w {
        32 => word,
        w => format!("((_ extract {} 0) {word})", w - 1),
    };
    let poison = match &m.poison {
        Some(p) => or(&[x.poison.clone(), app("select", &[p, &at])]),
        None => x.poison.clone(),
    };
    value(&bits, &poison, w)
}

/// The memory after a run-time store of `v` at index `x`.
pub(crate) fn store(s: &mut Script, m: &Mem, (base, x, from): (u32, &V, u32), v: &V) -> Mem {
    let at = address(base, x, from);
    let word = zext(32 - v.w, &v.bits);
    let bits = s.define("lm", Sort::Mem, &app("store", &[&m.bits, &at, &word]));
    // the word's poison is the value's, set or cleared
    let poison = m
        .poison
        .as_ref()
        .map(|p| s.define("lp", Sort::Flags, &app("store", &[p, &at, &v.poison])));
    Mem { bits, poison }
}

/// The memory where edges join: each edge's guard and its memory, the
/// last taken where no guard holds (the block then does not run).
pub(crate) fn join(s: &mut Script, ins: &[(String, Mem)]) -> Result<Mem, String> {
    let ((_, last), rest) = ins.split_last().ok_or("a block that no edge enters")?;
    let mut bits = last.bits.clone();
    let mut poison = last.poison.clone();
    for (g, m) in rest {
        bits = ite(g, &m.bits, &bits);
        poison = match (&m.poison, poison) {
            (Some(p), Some(q)) => Some(ite(g, p, &q)),
            (None, None) => None,
            _ => return Err("memories with and without poison join".into()),
        };
    }
    Ok(Mem {
        bits: s.define("lm", Sort::Mem, &bits),
        poison: poison.map(|p| s.define("lp", Sort::Flags, &p)),
    })
}

/// The result words of a return whose operands read `xs` (the returned
/// words, then the words stored at a constant index), with memory `m`:
/// each stored word in word order, a written array's from `m`.
pub(crate) fn results(f: &Func, xs: Vec<V>, m: &Mem) -> Vec<V> {
    let Some(mem) = f.memory.as_ref().filter(|m| m.written()) else {
        return xs;
    };
    let n = returned(mem, xs.len());
    let mut fixed = xs[n..].iter().cloned();
    let mut out = xs[..n].to_vec();
    for w in mem.words.iter().filter(|w| w.stored) {
        let a = &mem.arrays[w.array];
        match a.shadow {
            Some(_) => {
                let at = value(&lit(32, 0), "false", 32);
                out.push(load(m, shadowed(mem, w), &at, 32, a.width));
            }
            None => out.extend(fixed.next()),
        }
    }
    out
}

/// Build the [`crate::llvm_ir::Ins`] for a run-time store of `ty` `val` at
/// `(array, off, step, idx, from)` once `w` is checked by [`crate::llvm_mem`].
pub(crate) fn ins(
    (array, off, step, idx, from): (usize, u32, u32, Arg, u32),
    ty: &str,
    w: u32,
    val: &str,
) -> Result<crate::llvm_ir::Ins, String> {
    if w != step * 8 {
        return Err(format!(
            "a run-time store of `{ty}` in steps of {step} bytes"
        ));
    }
    Ok(crate::llvm_ir::Ins {
        name: None,
        width: w,
        kind: crate::llvm_ir::Kind::Store {
            array,
            off: off / step,
            base: 0,
            len: 0,
            idx,
            from,
            val: crate::llvm_ir::arg(val.trim(), w)?,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::{DEFINED, Mem, join};
    use crate::smtlib::Script;

    #[test]
    fn join_refuses_mixed_poison_memories() {
        let with_poison = Mem {
            bits: "m0".to_string(),
            poison: Some(DEFINED.to_string()),
        };
        let without_poison = Mem {
            bits: "m1".to_string(),
            poison: None,
        };
        let cases = [
            [
                ("g0".to_string(), with_poison.clone()),
                ("g1".to_string(), without_poison.clone()),
            ],
            [
                ("g0".to_string(), without_poison),
                ("g1".to_string(), with_poison),
            ],
        ];
        for pair in cases {
            let mut s = Script::new();
            let err = join(&mut s, &pair).unwrap_err();
            assert_eq!(err, "memories with and without poison join");
        }
    }
}
