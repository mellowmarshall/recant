//! C99 `struct` pointer parameters and multi-function `static` helper kernels
//! through the clang front (#4, #51, #53): real C99 struct kernels compiled by
//! clang for RV32IM (`clang -std=c99 -O1 --target=riscv32 -march=rv32im -S
//! -emit-llvm`) and natively (`clang -std=c99 -O0`) for compiled-C ground truth.
//!
//! Default Tier 1 tests run offline on every CI host (including hosts without
//! `clang`) against the committed real clang `.ll` and compiled-C golden
//! fixtures under `tests/data/clang_c99/`. Live `clang` verification stays
//! inside `#[ignore = "needs clang (host C99 RV32IM parity)"]`.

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
use recant_lift::clang_golden_suites::STRUCTS_SUITE;
use recant_lift::{Contract, Lifted, lift_clang, lift_clang_copy};

#[cfg(feature = "opt-in")]
const STRUCT_KERNELS: &str = include_str!("data/clang_c99/structs.c");
const STRUCTS_INPUTS: &str = include_str!("data/clang_c99/structs_inputs.tsv");

#[cfg(feature = "opt-in")]
const STRUCT_REFUSED: &str = include_str!("data/clang_c99/structs_refused.c");

/// `(name, scalar_arity, mem_words, stored_words)`.
const SPECS: [(&str, usize, usize, usize); 6] = [
    ("pid_step_q15", 2, 7, 2),
    ("chacha_qr_struct", 0, 4, 4),
    ("crc32_ctx_buf4", 0, 6, 2),
    ("fir4_ctx_q15", 0, 12, 0),
    ("vec2_mix", 2, 6, 4),
    ("nested_pair_xor", 0, 13, 9),
];

const STRUCTS_IR: &str = include_str!("data/clang_c99/structs_rv32im.ll");
const STRUCTS_GOLDEN: &str = include_str!("data/clang_c99/structs_golden.tsv");
const STRUCTS_REFUSED_IR: &str = include_str!("data/clang_c99/structs_refused_rv32im.ll");

fn check_spec(l: &Lifted, name: &str, scalar_arity: usize, mem_words: usize, stored_words: usize) {
    let w = l
        .memory
        .as_ref()
        .unwrap_or_else(|| panic!("{name}: expected wrapped data memory"));
    assert_eq!(
        l.inputs.len() - w.memory.words.len(),
        scalar_arity,
        "{name}"
    );
    assert_eq!(w.msize() as usize, mem_words, "{name}: memory words");
    assert_eq!(
        w.memory.words.iter().filter(|word| word.stored).count(),
        stored_words,
        "{name}: stored word count"
    );
}

fn check_refusals(ir: &str) {
    refused(
        ir,
        "no_restrict_struct",
        "pointer parameter `%0`",
        "@no_restrict_struct(",
    );
    refused(
        ir,
        "restrict_no_static_struct",
        "pointer parameter `%0`",
        "@restrict_no_static_struct(",
    );
    refused(
        ir,
        "float_field_struct",
        "floating point (`float`)",
        "load float",
    );
    refused(
        ir,
        "ptr_field_struct",
        "undeclared pointer load (`load ptr`)",
        "load ptr",
    );
    refused(ir, "packed_struct", "packed struct", "%struct.packed_s_t");
    refused(
        ir,
        "oob_struct_array",
        "out-of-bounds array index 4",
        "[4 x i32]",
    );
    refused(
        ir,
        "volatile_struct_field",
        "atomics or volatile",
        "load volatile",
    );
    refused(
        ir,
        "atomic_struct_field",
        "atomics or volatile",
        "load atomic",
    );
    refused(
        ir,
        "extern_call_in_struct_fn",
        "no allowed shape",
        "@ext_helper(",
    );
    let ok = lift_clang(ir, "valid_struct_neighbor").expect("valid neighbor lifts");
    check_mem(
        &ok,
        "valid_struct_neighbor",
        &[],
        &[0x1122_3344, 0x5566_7788],
        &[0x4444_44cc],
        &[],
    );
}

fn check_both(name: &str, mem: &[u32], rets: &[u32], stored: &[u32]) {
    let l = lift_clang(STRUCTS_IR, name).expect("consume lifts");
    check_mem(&l, name, &[], mem, rets, stored);
    let copy = lift_clang_copy(STRUCTS_IR, name).expect("copy lifts");
    assert_eq!(copy.contract, Contract::Copy);
    check_mem(&copy, name, &[], mem, rets, stored);
}

#[test]
fn clang_c99_struct_kernels_lift_and_match_compiled_c() {
    let inputs = parse_inputs(STRUCTS_INPUTS, STRUCTS_SUITE.width).expect("authoritative inputs");
    let golden = parse_golden(STRUCTS_GOLDEN);
    assert_inputs_match_golden(&inputs, &golden);
    assert_eq!(golden.len(), SPECS.len() * 16);
    let mut checked = 0usize;
    for (name, scalar_arity, mem_words, stored_words) in SPECS {
        let l = lift_clang(STRUCTS_IR, name).unwrap_or_else(|e| panic!("{name} failed: {e}"));
        check_spec(&l, name, scalar_arity, mem_words, stored_words);
        assert!(recant_lift::lift(STRUCTS_IR, name).is_err(), "{name}");
        let rows: Vec<_> = golden.iter().filter(|r| r.0 == name).collect();
        assert_eq!(rows.len(), 16, "{name}: 16 golden vectors");
        for (_, args, mem, rets, stored) in rows {
            assert_eq!(args.len(), scalar_arity, "{name}: golden scalar arity");
            let w = l.memory.as_ref().expect("wrapped");
            for word in &w.memory.words {
                let v = mem[w.memory.address(word) as usize];
                assert_eq!(v, mask(v, word.width), "{name}: golden mem width");
            }
            check_mem(&l, name, args, mem, rets, stored);
            checked += 1;
        }
    }
    assert_eq!(checked, SPECS.len() * 16);
}

#[test]
fn clang_c99_struct_standard_vectors_and_copy_contract() {
    // RFC 8439 §2.1.1 ChaCha20 quarter-round via struct + static rotl32.
    check_both(
        "chacha_qr_struct",
        &[0x1111_1111, 0x0102_0304, 0x9b8d_6f43, 0x0123_4567],
        &[],
        &[0xea2a_92f4, 0xcb1c_f8ce, 0x4581_472e, 0x5881_c4bb],
    );
    // IEEE 802.3 CRC-32 of "1234" via stateful crc_ctx_t + static crc32_step.
    let crc = !0x9be3_e0a3u32;
    check_both(
        "crc32_ctx_buf4",
        &[u32::MAX, 0, 49, 50, 51, 52],
        &[crc],
        &[crc, 4],
    );
    let r = parse_golden(STRUCTS_GOLDEN)
        .into_iter()
        .find(|r| r.0 == "nested_pair_xor")
        .expect("row");
    check_both("nested_pair_xor", &r.2, &r.3, &r.4);
}

#[test]
fn clang_c99_struct_refusals_fail_closed_by_name() {
    check_refusals(STRUCTS_REFUSED_IR);
}

/// Live end-to-end verification using the host's `clang` (`clang_bin`):
/// recompiles RV32IM struct IR and native C99 reference binary using the
/// single-source harness and authoritative inputs, checks exact parity against
/// both committed `.ll` fixtures and the golden table, lifts every kernel
/// forward and backward, and checks every refusal case live.
#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs clang (host C99 RV32IM parity)"]
fn live_clang_c99_structs_match_committed_ir_and_native_c() {
    let s = Scratch::new("structs", "live");
    let ir = rv32im_ir(&s, "structs.c", STRUCT_KERNELS, "-march=rv32im", &[]);
    let ref_ir = rv32im_ir(
        &s,
        "structs_refused.c",
        STRUCT_REFUSED,
        "-march=rv32im",
        &[],
    );
    assert_eq!(
        normalize_ir(&ir),
        normalize_ir(STRUCTS_IR),
        "structs_rv32im.ll drifted"
    );
    assert_eq!(
        normalize_ir(&ref_ir),
        normalize_ir(STRUCTS_REFUSED_IR),
        "structs_refused_rv32im.ll drifted"
    );
    s.file(STRUCTS_SUITE.src, STRUCT_KERNELS);
    let harness_src = s.file("harness.c", STRUCTS_SUITE.harness);
    let exe = compile_native(&s, &harness_src);
    let inputs = parse_inputs(STRUCTS_INPUTS, STRUCTS_SUITE.width).expect("authoritative inputs");
    let golden = parse_golden(STRUCTS_GOLDEN);
    assert_inputs_match_golden(&inputs, &golden);
    let got = run_reference(&exe, &inputs, STRUCTS_SUITE.width);
    assert_eq!(got.len(), golden.len());
    for (name, scalar_arity, mem_words, stored_words) in SPECS {
        let l = lift_clang(&ir, name).unwrap_or_else(|e| panic!("live {name} failed: {e}"));
        check_spec(&l, name, scalar_arity, mem_words, stored_words);
        for (row, (want_rets, want_stored)) in golden.iter().zip(&got).filter(|(r, _)| r.0 == name)
        {
            assert_eq!(
                (&row.3, &row.4),
                (want_rets, want_stored),
                "golden drifted at {name}"
            );
            check_mem(&l, name, &row.1, &row.2, want_rets, want_stored);
        }
    }
    check_refusals(&ref_ir);
}
