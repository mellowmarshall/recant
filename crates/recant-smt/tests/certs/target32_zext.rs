//! The bound lemma of an RV32IM index that is a `zext` of a mask (#540),
//! on the trusted side. On RV32IM the index of a `getelementptr` is the
//! `i32` word itself, so in the workloads' `huffman::count_lengths` the
//! index of `counts` is `%_0.i4 = zext nneg i8 %_10 to i32`, with `%_10 =
//! and i8 %_11, 15`. The lifter bounds it at 15 (the mask's bound kept
//! through the `zext`); the checker's bound lemma read only the `zext`, on
//! a free `i8`, and so claimed nothing below 256 (Z3: `lb0 = 16`). Now it
//! reads the `and` under the `zext` (`recant_smt::lift_load`). A `zext` of
//! anything else reads as before: the RV32IM `crc32::update_block` (a
//! `zext` of an `xor`) keeps its query. No solver but in the opt-in test.

use crate::grammar::symbol;
use crate::support::edit::edited;
use crate::target32::target32_ir::{BLOCK, KERNELS32};
use crate::target32_phi::deflate32;
use recant_smt::cert::{Certificate, Outcome};
use recant_smt::lift_load;
use recant_smt::llvm_ir::{self, Arg, Kind};

/// The workloads' `huffman::count_lengths` in the RV32IM crate of
/// `crate::target32_phi::deflate32`.
const COUNT_LENGTHS: &str = "7huffman13count_lengths(";

/// The bound lemma of the first run-time load of `sym` in `ir` whose index
/// is defined by a `zext` (`lift_load::lemmas`), from the reading alone.
fn zext_bound(ir: &str, sym: &str) -> Certificate {
    let f = llvm_ir::read(ir, sym).unwrap_or_else(|e| panic!("{e}"));
    let insts: Vec<_> = f.blocks.iter().flat_map(|b| &b.insts).collect();
    let by_zext = |idx: &Arg| {
        insts.iter().any(|d| {
            matches!((idx, &d.kind), (Arg::Local(n), Kind::Cast { op, .. })
                if d.name.as_deref() == Some(n.as_str()) && op == "zext")
        })
    };
    let load = insts
        .iter()
        .find(|i| matches!(&i.kind, Kind::Load { idx, .. } if by_zext(idx)))
        .expect("a run-time load at a `zext` index");
    let lemmas = lift_load::lemmas(&f, load).unwrap_or_else(|e| panic!("{e}"));
    let mut bounds = lemmas.into_iter().filter(|c| c.name.ends_with(" bound"));
    let b = bounds.next().expect("a bound lemma");
    assert!(bounds.next().is_none(), "one bound lemma");
    b
}

/// `count_lengths` with the mask's constant 15 changed to 16: the index
/// may then be 16, one past the 16 words of `counts`.
fn mask16(ir: &str) -> String {
    edited(ir, COUNT_LENGTHS, "and i8 %_11, 15", "and i8 %_11, 16")
}

/// The lemma reads the `and` under the `zext`: the index is the zero
/// extension of `b0 & 15`, claimed below the 16 words of `counts`. With
/// the mask 16 the lemma reads `b0 & 16`. A `zext` of an `xor` (RV32IM
/// `crc32::update_block`) reads the `zext` alone, as before #540.
#[test]
fn the_rv32im_zext_of_a_mask_is_read_with_its_mask() {
    let ir = deflate32();
    let sym = symbol(ir, COUNT_LENGTHS);
    let lemma = zext_bound(ir, &sym);
    let q = &lemma.query;
    assert!(
        q.contains("load bound below 16 on its definition `zext` of `and`"),
        "{q}"
    );
    assert!(q.contains("(bvand b0 (_ bv15 8))"), "{q}");
    let near = zext_bound(&mask16(ir), &sym);
    assert!(
        near.query.contains("(bvand b0 (_ bv16 8))"),
        "{}",
        near.query
    );
    let block = zext_bound(KERNELS32, &symbol(KERNELS32, BLOCK));
    let q = &block.query;
    assert!(
        q.contains("load bound below 256 on its definition `zext`\n"),
        "{q}"
    );
    assert!(!q.contains("` of `"), "{q}");
}

/// The lemma proves for `count_lengths` as rustc wrote it, and Z3 refutes
/// it for the mask 16 (the index 16).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn the_rv32im_zext_of_a_mask_bound_lemma_proves() {
    let z3 = crate::support::z3();
    let ir = deflate32();
    let sym = symbol(ir, COUNT_LENGTHS);
    let v = crate::support::prove(&z3, &zext_bound(ir, &sym)).expect("decided");
    println!("count_lengths: {:?} rlimit {}", v.outcome, v.rlimit);
    assert_eq!(v.outcome, Outcome::Proved);
    let v = crate::support::prove(&z3, &zext_bound(&mask16(ir), &sym)).expect("decided");
    println!("mask 16: {:?} rlimit {}", v.outcome, v.rlimit);
    assert!(matches!(v.outcome, Outcome::Refuted(_)), "{:?}", v.outcome);
}
