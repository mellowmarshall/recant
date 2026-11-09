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
//! **Poison, word by word.** LLVM poisons only the word a poison value is
//! stored into. So `M` has a second array `P` beside it, each word's
//! poison as a word (1 poison, 0 not) at the same address ([`Mem`]). At
//! the entry no word is poison; a store writes the stored value's poison
//! into `P`; a load, and a result word, is poison when its index is or
//! its word of `P` is not 0. A single flag for the whole memory would make
//! every later word poison once one poison value is stored: the claim
//! would then waive words LLVM defines, and a wrong program could prove.
//! While no store on a path may store poison, `P` is not built at all
//! (`None`), so a function that never stores poison has the query it
//! would have without it.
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
use crate::smtlib::{Script, Sort, app, eq, ite, lit, not, or, zext};
use std::collections::HashMap;

/// The function's own memory on one path (the module documentation).
#[derive(Clone, Debug)]
pub(crate) struct Mem {
    /// Its words: an SMT array.
    pub(crate) bits: String,
    /// Each word's poison (1) or not (0) at the word's address, an SMT
    /// array; `None` while no store on the path may have stored poison.
    pub(crate) poison: Option<String>,
}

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
        base += a.bytes / (a.width / 8);
    }
    Ok(base)
}

/// Add every word of each written array to the stored words (array and
/// byte offset), in word order.
pub(crate) fn words(arrays: &[Array], stored: &mut Vec<(usize, u32)>) {
    for (k, a) in arrays.iter().enumerate() {
        if a.shadow.is_some() {
            let size = a.width / 8;
            stored.extend((0..a.bytes / size).map(|i| (k, i * size)));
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
        out.push(m.arrays[w.array].width);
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
/// its parameter (in `env`, named `<array>@<byte>`), zero-extended.
pub(crate) fn initial(m: &Memory, env: &HashMap<String, V>) -> Result<Mem, String> {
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
        poison: None,
    })
}

/// The poison array where no word is poison yet: [`DATA`] with 0 at each
/// word of each written array (no other address of it is read).
fn clean(m: &Memory) -> String {
    let words = m
        .words
        .iter()
        .filter(|w| m.arrays[w.array].shadow.is_some());
    words.fold(DATA.to_string(), |p, w| {
        app(
            "store",
            &[&p, &lit(32, u64::from(shadowed(m, w))), &lit(32, 0)],
        )
    })
}

/// The address of word `w` of a written array in the function's own
/// memory: its word of the array's shadow.
fn shadowed(m: &Memory, w: &crate::llvm_mem::Word) -> u32 {
    m.arrays[w.array].shadow.unwrap_or(m.arrays[w.array].base) + w.index
}

/// The address `base + zext(x)` of an index `x` of width `from`.
fn address(base: u32, x: &V, from: u32) -> String {
    app(
        "bvadd",
        &[&lit(32, u64::from(base)), &zext(32 - from, &x.bits)],
    )
}

/// A run-time load of width `w` of a written array from `m`: the low `w`
/// bits of the word, poison with the index or with the word's poison.
pub(crate) fn load(m: &Mem, base: u32, x: &V, from: u32, w: u32) -> V {
    let at = address(base, x, from);
    let word = app("select", &[&m.bits, &at]);
    let bits = match w {
        32 => word,
        w => format!("((_ extract {} 0) {word})", w - 1),
    };
    let poison = match &m.poison {
        None => x.poison.clone(),
        Some(p) => {
            let marked = not(&eq(&app("select", &[p, &at]), &lit(32, 0)));
            or(&[x.poison.clone(), marked])
        }
    };
    value(&bits, &poison, w)
}

/// The memory after a run-time store of `v` at index `x`: the word, and
/// its poison (`mem`: the function's arrays).
pub(crate) fn store(
    s: &mut Script,
    mem: &Memory,
    m: &Mem,
    (base, x, from): (u32, &V, u32),
    v: &V,
) -> Mem {
    let at = address(base, x, from);
    let word = zext(32 - v.w, &v.bits);
    let bits = s.define("lm", Sort::Mem, &app("store", &[&m.bits, &at, &word]));
    let poison = match (&m.poison, v.poison.as_str()) {
        (None, "false") => None,
        (p, vp) => {
            let p = p.clone().unwrap_or_else(|| clean(mem));
            let mark = ite(vp, &lit(32, 1), &lit(32, 0));
            Some(s.define("lp", Sort::Mem, &app("store", &[&p, &at, &mark])))
        }
    };
    Mem { bits, poison }
}

/// The memory where edges join: each edge's guard and its memory, the
/// last taken where no guard holds (the block then does not run).
pub(crate) fn join(s: &mut Script, mem: &Memory, ins: &[(String, Mem)]) -> Result<Mem, String> {
    let ((_, last), rest) = ins.split_last().ok_or("a block that no edge enters")?;
    let mut bits = last.bits.clone();
    for (g, m) in rest {
        bits = ite(g, &m.bits, &bits);
    }
    let poison = match ins.iter().all(|(_, m)| m.poison.is_none()) {
        true => None,
        false => {
            let of = |m: &Mem| m.poison.clone().unwrap_or_else(|| clean(mem));
            let mut p = of(last);
            for (g, m) in rest {
                p = ite(g, &of(m), &p);
            }
            Some(s.define("lp", Sort::Mem, &p))
        }
    };
    Ok(Mem {
        bits: s.define("lm", Sort::Mem, &bits),
        poison,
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
