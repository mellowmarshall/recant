//! The bound lemma's reading of a run-time index that is a `phi` of
//! constants (#539). On RV32IM the index of a `getelementptr` is the `i32`
//! word itself ([`crate::llvm_mem`], #511); in rustc's
//! `deflate::length_index` it is `%.lcssa = phi i32 [ 28, %start ], ...,
//! [ 0, %bb6.i.28 ]`, 29 constants.
//!
//! [`crate::lift_load`]'s bound lemma reads a `phi` as free bits. Free
//! bits are not below an array's length, so that lemma is refuted for
//! such an index (Z3 gives `b = 29` for `length_index`'s 29 words). Here
//! a `phi` whose every incoming value is a constant ([`Arg::Int`]) is read
//! as free bits `b` with the premise that `b` is one of those constants:
//! the `phi` takes the value of the edge the run came by, and each is a
//! constant. A constant is never poison. The lemma then claims `b` below
//! the length, which holds exactly when every constant is below it. A
//! `phi` with any other incoming value (a local value, `poison`, `undef`)
//! keeps the free-bits reading.
//!
//! This is the statement the lifter states on its own reading
//! (recant-lift `index_phi`: the largest constant, below the words left),
//! with no code shared.

use crate::llvm_bv::{self, V};
use crate::llvm_ir::{Arg, Func};
use crate::smtlib::{Script, Sort, eq, lit, or};

/// The reading of index `%n` (of width `w`) when it is a `phi` of `f`
/// whose every incoming value is a constant: free bits `b`, one of them
/// by a premise of `s` (the module documentation).
pub(crate) fn constants(s: &mut Script, f: &Func, n: &str, w: u32) -> Option<V> {
    let phi = f
        .blocks
        .iter()
        .flat_map(|b| &b.phis)
        .find(|p| p.name == n)?;
    let ks: Vec<u64> = phi
        .incoming
        .iter()
        .map(|(a, _)| match a {
            Arg::Int(k) => Some(*k),
            _ => None,
        })
        .collect::<Option<_>>()?;
    let b = s.declare("b", Sort::Bv(w));
    let picks: Vec<String> = ks.iter().map(|k| eq(&b, &lit(w, *k))).collect();
    s.assert_named("phi_of_constants", &or(&picks));
    Some(llvm_bv::value(&b, "false", w))
}
