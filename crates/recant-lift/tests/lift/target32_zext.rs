//! Table-index `zext` tests for RV32IM (#545), split from `target32.rs` to stay
//! within the per-file LOC budget.

use super::{body_at, count_lengths32, deflate32, huffman32, symbol};
use crate::ir;
use crate::target32_ir::{self, BLOCK, KERNELS32};
use recant_lift::index_zext::part_of_access;
use recant_lift::llvm::{Op, Operand};
use recant_lift::target::Target;
use recant_lift::{Error, lift};

/// The run-time loads of `sym` in `ir` as the lifter reads them: each
/// index operand and its width (#545), and the names of its `zext`s.
fn loads(ir: &str, sym: &str) -> (Vec<(String, u32)>, Vec<String>) {
    let f = recant_lift::parse::function(ir, sym).unwrap_or_else(|e| panic!("{e}"));
    let insts: Vec<_> = f.blocks.iter().flat_map(|b| &b.insts).collect();
    let at = insts.iter().filter_map(|i| match &i.op {
        Op::Load(_, _, Operand::Local(x)) => Some((x.clone(), i.arg_width)),
        _ => None,
    });
    let zexts = insts.iter().filter(|i| matches!(i.op, Op::Zext(_)));
    (at.collect(), zexts.map(|i| i.name.clone()).collect())
}

/// The lines of the function of `ir` whose `define` line holds `at`.
fn lines_of(ir: &str, at: &str) -> String {
    let (_, b) = body_at(ir, at);
    b.into_iter().map(|(_, l)| l + "\n").collect()
}

/// The statistics of a lift: LLVM instructions, ancillas, compute
/// statements, R-MIR instructions.
fn stats(ir: &str, sym: &str) -> [usize; 4] {
    let s = lift(ir, sym).unwrap_or_else(|e| panic!("{e}")).stats;
    [
        s.llvm_instructions,
        s.ancillas,
        s.compute,
        s.rmir_instructions,
    ]
}

/// RV32IM's `crc32::update_block` (#545): each of its 8 table indexes is
/// a `zext i8 ... to i32` whose only use is the table's `getelementptr`,
/// so the lifter reads it as part of the access, as the host's `zext` to
/// `i64`: each load's index is the `i8` value (bounded below `2^8`, the
/// table's 256 words), and no `zext` is left.
#[test]
fn the_rv32im_table_index_zext_is_part_of_the_access() {
    let sym = symbol(KERNELS32, BLOCK);
    let (at, zexts) = loads(KERNELS32, &sym);
    let want: Vec<(String, u32)> = (0..8)
        .map(|k| match k {
            0 => ("_7.narrow.i".to_string(), 8),
            k => (format!("_7.narrow.i.{k}"), 8),
        })
        .collect();
    assert_eq!((at, zexts), (want, Vec::new()));
    let host = ir::ir_host();
    assert_eq!(stats(KERNELS32, &sym), [72, 8, 16, 49]);
    assert_eq!(stats(host, &symbol(host, BLOCK)), [72, 8, 16, 49]);
    let body = lines_of(KERNELS32, BLOCK);
    assert!(part_of_access(&body, "_6.i", Target::Riscv32));
    assert!(!part_of_access(&body, "_6.i", Target::X86_64));
    let host_body = lines_of(host, BLOCK);
    assert!(host_body.contains("%_5.i = zext i8 %_7.narrow.i to i64"));
    assert!(!part_of_access(&host_body, "_5.i", Target::X86_64));
}

/// The lifter's refusal of `target32_ir::host_zext_i32` (#566: the gate's
/// name table).
const HOST_ZEXT_I32: &str =
    "a local name used at another type than its definition's: `%_5.i` is `i32`, used as `i64`";

/// The near misses of the `zext` that is part of an access (#545), each
/// a real line changed in one place (`target32_ir`).
#[test]
fn near_misses_of_the_zext_in_an_access_keep_it_an_instruction() {
    let sym = symbol(KERNELS32, BLOCK);
    let uses = target32_ir::second_uses32();
    assert_eq!(uses.len(), 2);
    for (what, ir) in &uses {
        assert!(lift(ir, &sym).is_ok(), "{what}");
        let (at, zexts) = loads(ir, &sym);
        assert_eq!(at[0], ("_6.i".to_string(), 32), "{what}");
        assert!(
            at[1..]
                .iter()
                .all(|(x, w)| x.starts_with("_7.narrow.i.") && *w == 8),
            "{what}"
        );
        assert_eq!(zexts, ["_6.i"], "{what}");
        assert!(
            !part_of_access(&lines_of(ir, BLOCK), "_6.i", Target::Riscv32),
            "{what}"
        );
    }
    let nm = target32_ir::sext_index32();
    match lift(&nm.ir, &sym) {
        Err(e @ Error::Unsupported { .. }) => assert!(e.to_string().contains(nm.want), "{e}"),
        r => panic!("{}: {r:?}", nm.what),
    }
    let host = target32_ir::host_zext_i32(ir::ir_host());
    match lift(&host, &symbol(&host, BLOCK)) {
        Err(e @ Error::Unsupported { .. }) => {
            assert!(e.to_string().contains(HOST_ZEXT_I32), "{e}")
        }
        r => panic!("the host's `zext` to `i32`: {r:?}"),
    }
}

/// RV32IM's `count_lengths`, both copies (#545): the index of `counts`,
/// `zext nneg i8 (and i8 %_11, 15) to i32`, is part of the access.
#[test]
fn the_rv32im_count_lengths_index_is_its_mask() {
    for ir in [deflate32(), huffman32()] {
        let (sym, m) = count_lengths32(ir);
        let (at, zexts) = loads(&m, &sym);
        assert_eq!(at.len(), 16, "{sym}");
        assert!(
            at.iter().all(|(x, w)| x.ends_with("_10") && *w == 8),
            "{at:?}"
        );
        assert!(zexts.iter().all(|z| !z.ends_with("_0.i4")), "{zexts:?}");
        let nm = target32_ir::count_lengths_second_use(ir);
        let (sym, m) = count_lengths32(&nm.ir);
        match lift(&m, &sym) {
            Err(e @ Error::Unsupported { .. }) => assert!(e.to_string().contains(nm.want), "{e}"),
            r => panic!("{}: {r:?}", nm.what),
        }
    }
}
