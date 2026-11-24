//! A closed-form erase in the `lift-sim` certificate ([`crate::sim_lift`],
//! #762): a lifted program `C; out ^= r; E` whose last half is no `inv(C)`
//! (`Lifted::erased`). With no mirror to check, the whole program is one
//! compute half ([`crate::lift_split::whole`]): its segments run from the
//! begin and the loop's top through `E` to the end, and the end's claim is
//! the whole contract.
//!
//! **The end.** Where the run reaches the end (LLVM returns): each output
//! is the LLVM result word unless that is poison, each input is the word it
//! started with, and every ancilla is 0. The last two are claimed whatever
//! is poison.
//!
//! **The count at the top.** `E` erases the loop's counter by its closed
//! form, so the segment from the top needs the counter's relation to the
//! loop's own counter phi `%i` there. With the checker's count `n` of the
//! passes done (the counter's word at the top), the loop's form read from
//! the checker's own reading ([`crate::lift_erase_loop::form`]; the
//! lifter's stated pass count is never read) gives:
//! - a slice counter: `%i == n` (with [`crate::sim_lift_slice`]'s
//!   `%i <u %len`, so `%len != 0`);
//! - a counter from `start` with `trips` passes: `%i == start + n` and
//!   `n <u trips`.
//!
//! And each value the top states that an instruction outside the loop's
//! block defines (`%0 = xor i32 %word, %crc1`) is that instruction of the
//! values the top holds: the erase reads its ancilla's word from the inputs.
//!
//! As the slice and even-phi facts, each is assumed by the segment from the
//! top and claimed at every arrival there (`n` 0 by the entry, `n + 1` by
//! the back edge): it adds no trust.

use crate::lift_erase_loop::{Form, form};
use crate::lift_split::{Halves, whole};
use crate::llvm_bv::V;
use crate::llvm_ir::Func;
use crate::smtlib::{and, app, eq, lit};
use recant_lift::Lifted;
use recant_lift::relation::{Header, Holds};
use std::collections::HashMap;

/// The comment an erased program's query has: it is part of the query
/// text, so every other query stays as it was.
pub(crate) const ERASE_CLAIM: &str = " The program has no uncompute half: its last half is a closed-form erase, and C's end above is the program's end, where also each input variable holds the word it started with and every ancilla is 0, whatever is poison. At the loop's top its counter phi is the checker's count of the passes done (a slice counter), or its start plus that count with the count below the loop's pass count (a counter to a constant): assumed by the segment from the top, claimed at every arrival there; so is each stated value an instruction outside the loop defines, as that instruction of the values stated there.";

/// The erased program `l`'s one half, or why it is refused.
pub(crate) fn halves(f: &Func, l: &Lifted) -> Result<Halves, String> {
    let n = l.inputs.len();
    let [h] = l.headers.as_slice() else {
        return Err("an erased program has one loop".into());
    };
    let stored = f
        .memory
        .as_ref()
        .is_some_and(|m| m.words.iter().any(|w| w.stored));
    if !l.unrolled.is_empty() || stored {
        return Err("an erased program has no unrolled loop and stores no array word".into());
    }
    if l.outputs != (n..n + l.outputs.len()).collect::<Vec<_>>() {
        return Err("an erased program's outputs are not the variables after its inputs".into());
    }
    for (i, p) in f.params.iter().enumerate() {
        if h.holds.get(i) != Some(&Holds::Value(p.name.clone())) {
            return Err(format!(
                "the loop's top does not state input {i} as `%{}`",
                p.name
            ));
        }
    }
    let b = f.blocks.iter().position(|b| b.label == h.block);
    if b.and_then(|b| form(f, b, &h.facts)).is_none() {
        return Err("the erased program's loop is in no form of a closed-form exit".into());
    }
    whole(&l.module.main)
}

/// The count facts at the top of `f`'s block `block` stated by `h`, on the
/// LLVM values `env` with the count `n` (module doc; `false` where `env`
/// has no counter phi).
pub(crate) fn count_facts(
    f: &Func,
    (block, h): (usize, &Header),
    env: &HashMap<String, V>,
    n: &str,
) -> Vec<String> {
    let phi = |i: &str| env.get(i).map(|v| v.bits.clone());
    match form(f, block, &h.facts) {
        Some(Form::SliceLen { phi: i, .. }) => {
            vec![phi(&i).map_or("false".into(), |i| eq(&i, n))]
        }
        Some(Form::Counter {
            phi: i,
            start,
            trips,
            ..
        }) => vec![
            phi(&i).map_or("false".into(), |i| {
                eq(&i, &app("bvadd", &[&lit(32, u64::from(start)), n]))
            }),
            app("bvult", &[n, &lit(32, u64::from(trips))]),
        ],
        None => Vec::new(),
    }
    .into_iter()
    .chain(defs(f, (block, h), env))
    .collect()
}

/// The definitions at the loop's top (module doc): each stated value of an
/// instruction outside the loop's block whose operands `env` holds is that
/// instruction of them, bits and poison.
fn defs(f: &Func, (block, h): (usize, &Header), env: &HashMap<String, V>) -> Vec<String> {
    let stated = |n: &str| h.holds.contains(&Holds::Value(n.to_string()));
    let outside = f.blocks.iter().enumerate().filter(|(b, _)| *b != block);
    let insts = outside.flat_map(|(_, blk)| &blk.insts);
    let mut out = Vec::new();
    for i in insts {
        let Some(n) = i.name.as_deref().filter(|n| stated(n)) else {
            continue;
        };
        if let (Some(v), Ok((bits, poison))) = (env.get(n), crate::llvm_bv::parts(env, i)) {
            out.push(and(&[eq(&v.bits, &bits), eq(&v.poison, &poison)]));
        }
    }
    out
}

/// The end's claims beyond the outputs (module doc): each input variable
/// its start word of `start`, each ancilla of `ws` 0.
pub(crate) fn end_words(l: &Lifted, ws: &[String], start: &[String]) -> Vec<String> {
    let n = l.inputs.len();
    let inputs = (0..n).map(|i| eq(&ws[i], &start[i]));
    let ancillas = (n + l.outputs.len()..ws.len()).map(|i| eq(&ws[i], &lit(32, 0)));
    inputs.chain(ancillas).collect()
}
