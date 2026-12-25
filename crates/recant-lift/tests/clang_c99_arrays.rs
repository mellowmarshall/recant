//! C99 `restrict` pointers & fixed-length array kernels through the clang front
//! (#4, #51, #53): real C99 `[static restrict N]` kernels compiled by clang for
//! RV32IM (`clang -std=c99 -O1 --target=riscv32 -march=rv32im -S -emit-llvm`)
//! and natively (`clang -std=c99 -O0`) for compiled-C ground truth.
//!
//! Default Tier 1 tests run offline on every CI host (including hosts without
//! `clang`) against the committed real clang `.ll` and compiled-C golden
//! fixtures under `tests/data/clang_c99/`. Live `clang` verification stays
//! inside `#[ignore = "needs clang..."]`.

#[path = "support/clang_c99_golden.rs"]
mod clang_golden;
#[path = "support/clang_c99_mem.rs"]
mod clang_mem;
#[path = "support/clang_c99.rs"]
mod clang_support;

use clang_golden::parse_golden;
#[cfg(feature = "opt-in")]
use clang_mem::run_reference;
use clang_mem::{assert_inputs_match_golden, check_mem, mask};
use clang_support::refused;
#[cfg(feature = "opt-in")]
use clang_support::{Scratch, compile_native, rv32im_ir};
#[cfg(feature = "opt-in")]
use recant_lift::clang::normalize_ir;
use recant_lift::clang_golden::parse_inputs;
use recant_lift::clang_golden_suites::ARRAYS_SUITE;
use recant_lift::{Contract, Lifted, lift_clang, lift_clang_copy};

#[cfg(feature = "opt-in")]
const ARRAY_KERNELS: &str = include_str!("data/clang_c99/arrays.c");
const ARRAYS_INPUTS: &str = include_str!("data/clang_c99/arrays_inputs.tsv");

#[cfg(feature = "opt-in")]
const ARRAY_REFUSED: &str = include_str!("data/clang_c99/arrays_refused.c");

/// `(name, scalar_arity, mem_words, mem_mask)`.
const SPECS: [(&str, usize, usize, u32); 8] = [
    ("dot4", 0, 8, u32::MAX),
    ("fir4_q15", 0, 8, 0xffff),
    ("crc32_buf4", 1, 4, 0xff),
    ("sum8", 0, 8, u32::MAX),
    ("chacha_qr_buf", 0, 4, u32::MAX),
    ("rev4", 0, 4, u32::MAX),
    ("xor_mask4", 0, 8, u32::MAX),
    ("indexed_lut4", 1, 4, u32::MAX),
];

const ARRAYS_IR: &str = include_str!("data/clang_c99/arrays_rv32im.ll");
const ARRAYS_GOLDEN: &str = include_str!("data/clang_c99/arrays_golden.tsv");
const ARRAYS_REFUSED_IR: &str = include_str!("data/clang_c99/arrays_refused_rv32im.ll");

/// Verify lifted kernel `l` matches its declared `(scalar_arity, mem_words, mem_mask)`.
fn check_spec(l: &Lifted, name: &str, scalar_arity: usize, mem_words: usize, mem_mask: u32) {
    let w = l
        .memory
        .as_ref()
        .unwrap_or_else(|| panic!("{name}: expected wrapped data memory"));
    assert_eq!(
        l.inputs.len() - w.memory.words.len(),
        scalar_arity,
        "{name}: scalar arity"
    );
    assert_eq!(w.msize() as usize, mem_words, "{name}: memory words");
    assert!(!w.memory.arrays.is_empty(), "{name}: expected arrays");
    for arr in &w.memory.arrays {
        assert_eq!(
            mask(u32::MAX, arr.width),
            mem_mask,
            "{name}: array `{}` element mask",
            arr.param
        );
    }
}

fn check_refusals(ir: &str) {
    refused(ir, "plain_ptr", "pointer parameter `%0`", "@plain_ptr(");
    refused(ir, "decayed_arr", "pointer parameter `%0`", "@decayed_arr(");
    refused(
        ir,
        "restrict_no_static",
        "pointer parameter `%0`",
        "@restrict_no_static(",
    );
    refused(
        ir,
        "static_no_restrict",
        "pointer parameter `%0`",
        "@static_no_restrict(",
    );
    refused(ir, "volatile_arr", "atomics or volatile", "load volatile");
    refused(ir, "atomic_arr", "atomics or volatile", "load atomic");
    refused(ir, "oob_const", "misaligned or past the array", "load i32");
    refused(ir, "oob_loop", "misaligned or past the array", "load i32");
    refused(
        ir,
        "unbounded_idx",
        "a run-time index into an array",
        "load i32",
    );
    refused(
        ir,
        "unbounded_loop",
        "a run-time index into an array",
        "load i32",
    );
    refused(ir, "ret_ptr", "no allowed shape", "@ret_ptr(");
    let ok = lift_clang(ir, "valid_neighbor").expect("valid neighbor lifts");
    check_mem(
        &ok,
        "valid_neighbor",
        &[],
        &[0x1122_3344, 0, 0, 0x5566_7788],
        &[0x1122_3344 ^ 0x5566_7788],
        &[],
    );
}

#[test]
fn clang_c99_array_kernels_lift_and_match_compiled_c() {
    let inputs = parse_inputs(ARRAYS_INPUTS, ARRAYS_SUITE.width).expect("authoritative inputs");
    let golden = parse_golden(ARRAYS_GOLDEN);
    assert_inputs_match_golden(&inputs, &golden);
    assert_eq!(golden.len(), SPECS.len() * 16);
    let mut checked = 0usize;
    for (name, scalar_arity, mem_words, mem_mask) in SPECS {
        let l = lift_clang(ARRAYS_IR, name).unwrap_or_else(|e| panic!("{name} does not lift: {e}"));
        check_spec(&l, name, scalar_arity, mem_words, mem_mask);
        assert!(
            recant_lift::lift(ARRAYS_IR, name).is_err(),
            "{name}: rustc lift() must still refuse clang IR"
        );
        let rows: Vec<_> = golden.iter().filter(|r| r.0 == name).collect();
        assert_eq!(rows.len(), 16, "{name}: 16 golden vectors");
        for (_, args, mem, rets, stored) in rows {
            assert_eq!(args.len(), scalar_arity, "{name}: golden scalar arity");
            assert!(
                mem.iter().all(|&v| v == (v & mem_mask)),
                "{name}: golden mem outside mask {mem_mask:#x}"
            );
            check_mem(&l, name, args, mem, rets, stored);
            checked += 1;
        }
    }
    assert_eq!(checked, SPECS.len() * 16);
}

#[test]
fn clang_c99_array_standard_vectors_and_copy_contract() {
    // RFC 8439 §2.1.1 full 4-word ChaCha20 quarter-round in place.
    let qr_in = [0x1111_1111, 0x0102_0304, 0x9b8d_6f43, 0x0123_4567];
    let qr_out = [0xea2a_92f4, 0xcb1c_f8ce, 0x4581_472e, 0x5881_c4bb];
    let qr = lift_clang(ARRAYS_IR, "chacha_qr_buf").expect("chacha_qr_buf lifts");
    check_mem(&qr, "chacha_qr_buf", &[], &qr_in, &[], &qr_out);
    let qr_copy = lift_clang_copy(ARRAYS_IR, "chacha_qr_buf").expect("copy lifts");
    assert_eq!(qr_copy.contract, Contract::Copy);
    check_mem(&qr_copy, "chacha_qr_buf(copy)", &[], &qr_in, &[], &qr_out);

    // IEEE 802.3 CRC-32 of "1234": ~crc32_buf4(0xffffffff, b"1234") == 0x9be3e0a3.
    let crc = lift_clang(ARRAYS_IR, "crc32_buf4").expect("crc32_buf4 lifts");
    check_mem(
        &crc,
        "crc32_buf4",
        &[0xffff_ffff],
        &[b'1' as u32, b'2' as u32, b'3' as u32, b'4' as u32],
        &[!0x9be3_e0a3u32],
        &[],
    );

    // In-place array reversal and masked XOR under both contracts.
    let rev = lift_clang(ARRAYS_IR, "rev4").expect("rev4 lifts");
    check_mem(&rev, "rev4", &[], &[1, 2, 3, 4], &[], &[4, 3, 2, 1]);
    let rev_copy = lift_clang_copy(ARRAYS_IR, "rev4").expect("rev4 copy lifts");
    check_mem(
        &rev_copy,
        "rev4(copy)",
        &[],
        &[1, 2, 3, 4],
        &[],
        &[4, 3, 2, 1],
    );
}

#[test]
fn clang_c99_array_refusals_fail_closed_by_name() {
    check_refusals(ARRAYS_REFUSED_IR);
}

/// Live end-to-end verification using the host's `clang` (`RECANT_CLANG`):
/// recompiles RV32IM array IR and native C99 reference binary using the
/// single-source harness and authoritative inputs, checks exact bit-for-bit
/// parity against the committed golden table, lifts every kernel forward and
/// backward, and checks every refusal case live.
#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs clang with riscv32 target; run with --ignored"]
fn live_clang_c99_arrays_match_committed_ir_and_native_c() {
    let s = Scratch::new("arrays", "live");
    let ir = rv32im_ir(&s, "arrays.c", ARRAY_KERNELS, "-march=rv32im", &[]);
    let ref_ir = rv32im_ir(&s, "arrays_refused.c", ARRAY_REFUSED, "-march=rv32im", &[]);
    assert_eq!(
        normalize_ir(&ir),
        normalize_ir(ARRAYS_IR),
        "committed arrays_rv32im.ll drifted from live clang"
    );
    assert_eq!(
        normalize_ir(&ref_ir),
        normalize_ir(ARRAYS_REFUSED_IR),
        "committed arrays_refused_rv32im.ll drifted from live clang"
    );
    s.file(ARRAYS_SUITE.src, ARRAY_KERNELS);
    let harness_src = s.file("harness.c", ARRAYS_SUITE.harness);
    let exe = compile_native(&s, &harness_src);
    let inputs = parse_inputs(ARRAYS_INPUTS, ARRAYS_SUITE.width).expect("authoritative inputs");
    let golden = parse_golden(ARRAYS_GOLDEN);
    assert_inputs_match_golden(&inputs, &golden);
    let got = run_reference(&exe, &inputs, ARRAYS_SUITE.width);
    assert_eq!(got.len(), golden.len());
    for (name, scalar_arity, mem_words, mem_mask) in SPECS {
        let l = lift_clang(&ir, name).unwrap_or_else(|e| panic!("live {name} failed: {e}"));
        check_spec(&l, name, scalar_arity, mem_words, mem_mask);
        for (row, (want_rets, want_stored)) in golden.iter().zip(&got).filter(|(r, _)| r.0 == name)
        {
            assert_eq!(
                (&row.3, &row.4),
                (want_rets, want_stored),
                "golden drifted from live clang C99 at {name}"
            );
            check_mem(&l, name, &row.1, &row.2, want_rets, want_stored);
        }
    }
    check_refusals(&ref_ir);
}
