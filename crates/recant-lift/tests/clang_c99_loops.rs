//! C99 input-bounded loops over `[static restrict CAP]` arrays through the
//! clang front (#910, #51, #53): real C99 kernels whose trip count is a
//! run-time length clamped to the array's static capacity (`n < CAP ? n : CAP`
//! or `i < n && i < CAP`), compiled by clang for RV32IM
//! (`clang -std=c99 -O1 --target=riscv32 -march=rv32im -S -emit-llvm`) and
//! natively (`clang -std=c99 -O0`) for compiled-C ground truth.
//!
//! Default tests run offline against the committed real clang `.ll` and
//! compiled-C golden fixtures under `tests/data/clang_c99/`; live `clang`
//! verification stays inside `#[ignore = "needs clang..."]`.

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
use recant_lift::clang_golden_suites::LOOPS_SUITE;
use recant_lift::{Contract, Lifted, lift_clang, lift_clang_copy};

#[cfg(feature = "opt-in")]
const LOOP_KERNELS: &str = include_str!("data/clang_c99/loops.c");
const LOOPS_INPUTS: &str = include_str!("data/clang_c99/loops_inputs.tsv");
#[cfg(feature = "opt-in")]
const LOOP_REFUSED: &str = include_str!("data/clang_c99/loops_refused.c");
const LOOPS_IR: &str = include_str!("data/clang_c99/loops_rv32im.ll");
const LOOPS_GOLDEN: &str = include_str!("data/clang_c99/loops_golden.tsv");
const LOOPS_REFUSED_IR: &str = include_str!("data/clang_c99/loops_refused_rv32im.ll");

/// `(name, scalar_arity, mem_words, mem_mask)`.
const SPECS: [(&str, usize, usize, u32); 7] = [
    ("crc32_len16", 2, 16, 0xff),
    ("adler32_len16", 2, 16, 0xff),
    ("fletcher16_len16", 1, 16, 0xff),
    ("fnv1a_len16", 1, 16, 0xff),
    ("fir_q15_n8", 1, 16, 0xffff),
    ("dot_n8", 1, 16, u32::MAX),
    ("max_n8", 1, 8, u32::MAX),
];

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
    for arr in &w.memory.arrays {
        assert_eq!(
            mask(u32::MAX, arr.width),
            mem_mask,
            "{name}: array `{}` element mask",
            arr.param
        );
    }
}

/// `bytes` zero-padded to the 16-byte capacity, one byte per memory word.
fn buf16(bytes: &[u8]) -> Vec<u32> {
    let mut out: Vec<u32> = bytes.iter().map(|&b| u32::from(b)).collect();
    out.resize(16, 0);
    out
}

fn check_refusals(ir: &str) {
    refused(
        ir,
        "unclamped_n",
        "a run-time index into an array: loop bound `%1` is not clamped to a constant capacity",
        "load i32",
    );
    refused(
        ir,
        "clamp_over_cap",
        "loop bound `%3` clamped to 12, above the capacity 8 of `%0`",
        "@llvm.umin.i32",
    );
    refused(
        ir,
        "narrow_counter",
        "loop counter `%8` is `i8`, narrower than the `i32` bound `%1`: it can wrap",
        "zext i8",
    );
    refused(
        ir,
        "start_counter",
        "loop counter `%9` starts at `%1`, not 0: it can start past the bound `%4` and wrap",
        "add i32 %9, 1",
    );
    refused(
        ir,
        "store_prefix",
        "a store in a loop bounded by run-time `%4`: only reads are taken",
        "store i32",
    );
    let ok = lift_clang(ir, "valid_neighbor").expect("valid neighbor lifts");
    let a = [1, 2, 3, 4, 5, 6, 7, 0x8000_0000];
    for (n, want) in [
        (0u32, 0u32),
        (1, 1),
        (3, 6),
        (8, 0x8000_001c),
        (9, 0x8000_001c),
        (u32::MAX, 0x8000_001c),
    ] {
        check_mem(&ok, "valid_neighbor", &[n], &a, &[want], &[]);
    }
}

#[test]
fn clang_c99_loop_kernels_lift_and_match_compiled_c() {
    let inputs = parse_inputs(LOOPS_INPUTS, LOOPS_SUITE.width).expect("authoritative inputs");
    let golden = parse_golden(LOOPS_GOLDEN);
    assert_inputs_match_golden(&inputs, &golden);
    assert_eq!(golden.len(), SPECS.len() * 16);
    let mut checked = 0usize;
    for (name, scalar_arity, mem_words, mem_mask) in SPECS {
        let l = lift_clang(LOOPS_IR, name).unwrap_or_else(|e| panic!("{name} does not lift: {e}"));
        check_spec(&l, name, scalar_arity, mem_words, mem_mask);
        assert!(
            recant_lift::lift(LOOPS_IR, name).is_err(),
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
fn clang_c99_bounded_loop_preserves_shared_exit_icmp_for_data_users() {
    let ir = r#"target datalayout = "e-m:e-p:32:32-i64:64-n32-S128"
target triple = "riscv32-unknown-unknown"

define dso_local i32 @last(ptr noalias noundef readonly align 4 dereferenceable(32) %0, i32 noundef %1) local_unnamed_addr {
  %3 = tail call i32 @llvm.umin.i32(i32 %1, i32 8)
  %4 = icmp eq i32 %1, 0
  br i1 %4, label %5, label %7

5:
  %6 = phi i32 [ 0, %2 ], [ %16, %7 ]
  ret i32 %6

7:
  %8 = phi i32 [ %12, %7 ], [ 0, %2 ]
  %9 = phi i32 [ %16, %7 ], [ 0, %2 ]
  %10 = getelementptr inbounds nuw i32, ptr %0, i32 %8
  %11 = load i32, ptr %10, align 4
  %12 = add nuw nsw i32 %8, 1
  %13 = icmp eq i32 %12, %3
  %14 = zext i1 %13 to i32
  %15 = xor i32 %11, %14
  %16 = add i32 %15, %9
  br i1 %13, label %5, label %7
}

declare i32 @llvm.umin.i32(i32, i32) #1

attributes #1 = { nocallback nofree nosync nounwind speculatable willreturn memory(none) }
"#;
    let l = lift_clang(ir, "last").expect("shared-icmp bounded loop lifts");
    let zeros = [0u32; 8];
    check_mem(&l, "last", &[0], &zeros, &[0], &[]);
    check_mem(&l, "last", &[1], &zeros, &[1], &[]);
    check_mem(&l, "last", &[3], &zeros, &[1], &[]);
    check_mem(&l, "last", &[8], &zeros, &[1], &[]);
    let vals = [10u32, 20, 30, 40, 50, 60, 70, 80];
    check_mem(&l, "last", &[3], &vals, &[10 + 20 + (30 ^ 1)], &[]);
    check_mem(&l, "last", &[1], &vals, &[10 ^ 1], &[]);
}

#[test]
fn clang_c99_loop_published_check_values_and_workloads() {
    // CRC-32/ISO-HDLC check value: CRC-32("123456789") == 0xCBF43926.
    let crc = lift_clang(LOOPS_IR, "crc32_len16").expect("crc32_len16 lifts");
    let check = buf16(b"123456789");
    check_mem(
        &crc,
        "crc32_len16",
        &[!0, 9],
        &check,
        &[!0xCBF4_3926u32],
        &[],
    );
    // Adler-32("Wikipedia") == 0x11E60398 (RFC 1950 checksum).
    let adler = lift_clang(LOOPS_IR, "adler32_len16").expect("adler32_len16 lifts");
    let wiki = buf16(b"Wikipedia");
    check_mem(&adler, "adler32_len16", &[1, 9], &wiki, &[0x11E6_0398], &[]);
    // Fletcher-16 check values: "abcde" 0xC8F0, "abcdef" 0x2057, "abcdefgh" 0x0627.
    let fl = lift_clang(LOOPS_IR, "fletcher16_len16").expect("fletcher16_len16 lifts");
    let abc = buf16(b"abcdefgh");
    for (n, want) in [(5, 0xC8F0), (6, 0x2057), (8, 0x0627)] {
        check_mem(&fl, "fletcher16_len16", &[n], &abc, &[want], &[]);
    }
    // FNV-1a 32-bit: "" 0x811C9DC5, "a" 0xE40C292C, "foobar" 0xBF9CF968.
    let fnv = lift_clang(LOOPS_IR, "fnv1a_len16").expect("fnv1a_len16 lifts");
    check_mem(&fnv, "fnv1a_len16", &[0], &buf16(b""), &[0x811C_9DC5], &[]);
    check_mem(&fnv, "fnv1a_len16", &[1], &buf16(b"a"), &[0xE40C_292C], &[]);
    let foobar = buf16(b"foobar");
    check_mem(&fnv, "fnv1a_len16", &[6], &foobar, &[0xBF9C_F968], &[]);

    // Shared inputs with the `recant_workloads` Rust goldens: every
    // golden row's run-time prefix (`len` clamped to 16).
    let golden = parse_golden(LOOPS_GOLDEN);
    let mut shared = 0usize;
    for (name, args, mem, rets, _) in &golden {
        let bytes: Vec<u8> = mem.iter().map(|&b| b as u8).collect();
        let n = (args[args.len() - 1] as usize).min(16);
        let want = match name.as_str() {
            "crc32_len16" if args[0] == u32::MAX => !recant_workloads::crc32::checksum(&bytes[..n]),
            "adler32_len16" if args[0] == 1 => recant_workloads::adler32::checksum(&bytes[..n]),
            "adler32_len16" if (args[0] & 0xffff) < 65_521 && (args[0] >> 16) < 65_521 => {
                recant_workloads::adler32::update(args[0], &bytes[..n])
            }
            _ => continue,
        };
        assert_eq!(rets, &[want], "{name}{args:x?}: recant_workloads golden");
        let l = lift_clang(LOOPS_IR, name).expect("lifts");
        check_mem(&l, name, args, mem, &[want], &[]);
        shared += 1;
    }
    assert!(
        shared >= 16,
        "only {shared} rows shared with recant_workloads"
    );
}

#[test]
fn clang_c99_loop_copy_contract_matches_consume() {
    let dot = lift_clang_copy(LOOPS_IR, "dot_n8").expect("dot_n8 copy lifts");
    assert_eq!(dot.contract, Contract::Copy);
    let mut mem = vec![1, 2, 3, 4, 5, 6, 7, 8];
    mem.extend([8, 7, 6, 5, 4, 3, 2, 1]);
    for (n, want) in [(0u32, 0u32), (1, 8), (4, 60), (8, 120), (100, 120)] {
        check_mem(&dot, "dot_n8(copy)", &[n], &mem, &[want], &[]);
    }
}

#[test]
fn clang_c99_loop_refusals_fail_closed_by_name() {
    check_refusals(LOOPS_REFUSED_IR);
}

/// Live end-to-end verification using the host's `clang` (`RECANT_CLANG`):
/// recompiles the RV32IM loop IR and the native C99 reference binary from the
/// single-source harness and authoritative inputs, checks exact parity
/// against the committed golden table, lifts every kernel forward and
/// backward, and checks every refusal live.
#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs clang with riscv32 target; run with --ignored"]
fn live_clang_c99_loops_match_committed_ir_and_native_c() {
    let s = Scratch::new("loops", "live");
    let ir = rv32im_ir(&s, "loops.c", LOOP_KERNELS, "-march=rv32im", &[]);
    let ref_ir = rv32im_ir(&s, "loops_refused.c", LOOP_REFUSED, "-march=rv32im", &[]);
    assert_eq!(
        normalize_ir(&ir),
        normalize_ir(LOOPS_IR),
        "committed loops_rv32im.ll drifted from live clang"
    );
    assert_eq!(
        normalize_ir(&ref_ir),
        normalize_ir(LOOPS_REFUSED_IR),
        "committed loops_refused_rv32im.ll drifted from live clang"
    );
    s.file(LOOPS_SUITE.src, LOOP_KERNELS);
    let harness_src = s.file("harness.c", LOOPS_SUITE.harness);
    let exe = compile_native(&s, &harness_src);
    let inputs = parse_inputs(LOOPS_INPUTS, LOOPS_SUITE.width).expect("authoritative inputs");
    let golden = parse_golden(LOOPS_GOLDEN);
    assert_inputs_match_golden(&inputs, &golden);
    let got = run_reference(&exe, &inputs, LOOPS_SUITE.width);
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
