//! C99 `static const` lookup tables and local stack `alloca` arrays through the
//! clang front (#4, #51, #53, #880): real C99 crypto/DSP kernels compiled by
//! clang for RV32IM (`clang -std=c99 -O1 --target=riscv32 -march=rv32im -S
//! -emit-llvm`) and natively (`clang -std=c99 -O0`) for compiled-C ground truth.
//!
//! Default Tier 1 tests run offline on every CI host (including hosts without
//! `clang`) against the committed real clang `.ll` and compiled-C golden
//! fixtures under `tests/data/clang_c99/`, checking both R-MIR and `recant-emu`
//! forward and backward bit-exact. Live `clang` verification stays inside
//! `#[ignore = "needs clang (host C99 RV32IM parity)"]`.

#[path = "support/clang_c99_golden.rs"]
mod clang_golden;
#[path = "support/clang_c99_mem.rs"]
mod clang_mem;
#[path = "support/clang_c99.rs"]
mod clang_support;

use clang_golden::parse_golden;
use clang_mem::{check_mem, run_reference};
use clang_support::{Scratch, compile_native, mask, refused, rv32im_ir};
use recant_backend::Compiled;
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::clang::normalize_ir;
use recant_lift::wrap::{FUEL, Wrapped};
use recant_lift::{Contract, Lifted, lift_clang, lift_clang_copy};
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use std::path::PathBuf;

const TABLE_KERNELS: &str = include_str!("data/clang_c99/tables.c");
const TABLE_REFUSED: &str = include_str!("data/clang_c99/tables_refused.c");
const TABLES_IR: &str = include_str!("data/clang_c99/tables_rv32im.ll");
const TABLES_GOLDEN: &str = include_str!("data/clang_c99/tables_golden.tsv");
const TABLES_REFUSED_IR: &str = include_str!("data/clang_c99/tables_refused_rv32im.ll");

/// `(name, scalar_arity, param_words, table_count, has_memory)`.
const SPECS: [(&str, usize, usize, usize, bool); 8] = [
    ("crc32_table_buf8", 1, 8, 1, true),
    ("aes_subbytes16", 0, 16, 1, true),
    ("aes_subword", 1, 0, 1, true),
    ("wave_lut_q15", 1, 0, 1, true),
    ("const_key_mix", 1, 0, 1, true),
    ("chacha_col_round_local", 0, 16, 0, true),
    ("local_fir4_scratch", 0, 8, 1, true),
    ("local_zero_accum", 2, 0, 0, false),
];

fn full_mem(w: &Wrapped, param_mem: &[u32]) -> Vec<u32> {
    let mut mem = vec![0u32; w.msize() as usize];
    let mut pos = 0usize;
    for a in w.memory.arrays.iter().filter(|a| a.init.is_none()) {
        let n = a.len() as usize;
        mem[a.base as usize..][..n].copy_from_slice(&param_mem[pos..pos + n]);
        pos += n;
    }
    assert_eq!(pos, param_mem.len(), "param memory length");
    for (base, ws) in w.memory.tables() {
        mem[base as usize..][..ws.len()].copy_from_slice(ws);
    }
    mem
}

fn compile_lifted(l: &Lifted, name: &str) -> Compiled {
    if let Some(w) = &l.memory {
        let c = recant_mir::wf::check(&w.module).expect("checked wrapped module");
        recant_backend::compile_mem(&c, w.msize())
            .unwrap_or_else(|e| panic!("{name}: compile_mem failed: {e}"))
    } else {
        let c = l.checked().expect("checked scalar module");
        recant_backend::compile(&c).unwrap_or_else(|e| panic!("{name}: compile failed: {e}"))
    }
}

fn check_emu_roundtrip(b: &Compiled, name: &str, start: &[u32], expect: &[u32]) {
    for (from, to, dir) in [
        (start, expect, EmuDir::Forward),
        (expect, start, EmuDir::Backward),
    ] {
        match b.run(b.load(from, dir), 10_000_000) {
            Outcome::Done(got) => assert_eq!(got, to, "{name}: emu {dir:?}"),
            o => panic!("{name}: emu {dir:?}: {o:?}"),
        }
    }
}

fn check_both_machines(
    l: &Lifted,
    b: &Compiled,
    name: &str,
    args: &[u32],
    param_mem: &[u32],
    rets: &[u32],
    stored: &[u32],
) {
    if let Some(w) = &l.memory {
        let mem = full_mem(w, param_mem);
        check_mem(l, name, args, &mem, rets, stored);
        let mut start = w.store(l, args);
        start.extend_from_slice(&mem);
        let vars = w.module.vars.len();
        let mut expect = match l.contract {
            Contract::Copy => {
                let mut e = start.clone();
                for (word, x) in w.memory.words.iter().zip(&w.inputs) {
                    e[*x] = mem[w.memory.address(word) as usize];
                }
                e
            }
            Contract::Consume => {
                let mut e = vec![0; vars];
                e.extend_from_slice(&mem);
                e
            }
        };
        let mut k = 0;
        for word in &w.memory.words {
            if word.stored {
                expect[vars + w.memory.address(word) as usize] = stored[k];
                k += 1;
            }
        }
        for (j, r) in rets.iter().enumerate() {
            expect[l.outputs[j]] = mask(*r, l.out_widths[j]);
        }
        check_emu_roundtrip(b, name, &start, &expect);
    } else {
        assert!(param_mem.is_empty() && stored.is_empty(), "{name}: scalar");
        let c = l.checked().expect("checked scalar module");
        assert_eq!(recant_mir::park::check(&c), Ok(()), "{name}: park flags");
        let start = l.store(args);
        let mut expect = match l.contract {
            Contract::Copy => start.clone(),
            Contract::Consume => vec![0; start.len()],
        };
        assert_eq!(l.outputs.len(), rets.len(), "{name}: return count");
        for (j, r) in rets.iter().enumerate() {
            expect[l.outputs[j]] = mask(*r, l.out_widths[j]);
        }
        let end = run(&c, Dir::Forward, FUEL, 1 << 20, &start)
            .unwrap_or_else(|s| panic!("{name}: forward stopped: {s}"));
        assert_eq!(end, expect, "{name}: forward end");
        let back = run(&c, Dir::Backward, FUEL, 1 << 20, &end)
            .unwrap_or_else(|s| panic!("{name}: backward stopped: {s}"));
        assert_eq!(back, start, "{name}: backward restores input");
        check_emu_roundtrip(b, name, &start, &expect);
    }
}

fn check_spec(
    l: &Lifted,
    name: &str,
    scalar_arity: usize,
    param_words: usize,
    table_count: usize,
    has_memory: bool,
) {
    assert_eq!(l.memory.is_some(), has_memory, "{name}: has_memory");
    if let Some(w) = &l.memory {
        assert_eq!(
            l.inputs.len() - w.memory.words.len(),
            scalar_arity,
            "{name}: scalar arity"
        );
        let pwords: usize = w
            .memory
            .arrays
            .iter()
            .filter(|a| a.init.is_none())
            .map(|a| a.len() as usize)
            .sum();
        assert_eq!(pwords, param_words, "{name}: param words");
        assert_eq!(w.memory.tables().len(), table_count, "{name}: table count");
    } else {
        assert_eq!(l.inputs.len(), scalar_arity, "{name}: scalar arity");
    }
}

fn fn_ir<'a>(ir: &'a str, name: &str) -> &'a str {
    let key = format!("@{name}(");
    let start = ir.find(&key).unwrap_or_else(|| panic!("missing {key}"));
    let rest = &ir[start..];
    let end = rest.find("\n}\n").expect("closing brace");
    &rest[..end + 3]
}

fn check_refusals(ir: &str) {
    refused(ir, "mut_global_write", "mutable global", "@MUT_TBL =");
    refused(ir, "mut_global_read", "mutable global", "@MUT_TBL =");
    refused(
        ir,
        "ext_const_read",
        "external or non-internal linkage",
        "@EXT_TBL =",
    );
    refused(
        ir,
        "float_const_read",
        "floating point",
        "@float_const_read(",
    );
    refused(ir, "ptr_const_read", "pointer element type", "@PTR_TBL =");
    refused(
        ir,
        "unbounded_table_idx",
        "a run-time index into an array",
        "load i32",
    );
    refused(ir, "oob_mask_table_idx", "bounds at 4", "load i32");
    refused(
        ir,
        "uninit_local_read",
        "before a store or a fill sets it",
        "alloca [4 x i32]",
    );
    refused(
        ir,
        "escape_local_call",
        "escaping local `alloca` pointer",
        "@ext_sink(",
    );
    refused(
        ir,
        "escape_local_store",
        "escaping local `alloca` pointer",
        "store ptr",
    );
    refused(
        ir,
        "vla_local",
        "variable-length or counted `alloca`",
        "alloca i32, i32",
    );
    refused(
        ir,
        "local_dyn_idx",
        "non-constant index",
        "getelementptr inbounds nuw [4 x i32]",
    );
    let ok = lift_clang(ir, "valid_table_neighbor").expect("valid neighbor lifts");
    let b = compile_lifted(&ok, "valid_table_neighbor");
    check_both_machines(
        &ok,
        &b,
        "valid_table_neighbor",
        &[2],
        &[],
        &[0x3333_3333],
        &[],
    );
}

#[test]
fn clang_c99_table_and_alloca_kernels_lift_and_match_compiled_c_and_emu() {
    // Confirm the committed Clang 21 IR actually exercises real constant globals
    // and real stack allocas (not SROA'd away).
    assert!(TABLES_IR.contains("@CRC32_TAB = internal unnamed_addr constant [256 x i32]"));
    assert!(TABLES_IR.contains("@AES_SBOX = internal unnamed_addr constant [256 x i8]"));
    assert!(TABLES_IR.contains("@WAVE_Q15 = internal unnamed_addr constant [16 x i16]"));
    assert!(TABLES_IR.contains("@SIGMA = internal unnamed_addr constant [4 x i32]"));
    for name in [
        "chacha_col_round_local",
        "local_fir4_scratch",
        "local_zero_accum",
    ] {
        let body = fn_ir(TABLES_IR, name);
        assert!(body.contains(" = alloca ["), "{name}: expected real alloca");
        assert!(
            body.contains("@llvm.lifetime.start.p0(i64 "),
            "{name}: expected Clang 21 2-arg lifetime.start"
        );
    }
    assert!(fn_ir(TABLES_IR, "local_zero_accum").contains("@llvm.memset.p0.i32("));
    assert!(fn_ir(TABLES_IR, "chacha_col_round_local").contains("@llvm.memcpy.p0.p0.i32("));

    let golden = parse_golden(TABLES_GOLDEN);
    assert_eq!(golden.len(), SPECS.len() * 16);
    let mut checked = 0usize;
    for (name, scalar_arity, param_words, table_count, has_memory) in SPECS {
        let l = lift_clang(TABLES_IR, name).unwrap_or_else(|e| panic!("{name} failed: {e}"));
        check_spec(&l, name, scalar_arity, param_words, table_count, has_memory);
        assert!(
            recant_lift::lift(TABLES_IR, name).is_err(),
            "{name}: rustc lift() must refuse clang IR"
        );
        let b = compile_lifted(&l, name);
        let rows: Vec<_> = golden.iter().filter(|r| r.0 == name).collect();
        assert_eq!(rows.len(), 16, "{name}: 16 golden vectors");
        for (_, args, param_mem, rets, stored) in rows {
            assert_eq!(args.len(), scalar_arity, "{name}: golden scalar arity");
            check_both_machines(&l, &b, name, args, param_mem, rets, stored);
            checked += 1;
        }
    }
    assert_eq!(checked, SPECS.len() * 16);
}

fn check_consume_and_copy(
    name: &str,
    args: &[u32],
    param_mem: &[u32],
    rets: &[u32],
    stored: &[u32],
) {
    let l = lift_clang(TABLES_IR, name).expect("consume lifts");
    let b = compile_lifted(&l, name);
    check_both_machines(&l, &b, name, args, param_mem, rets, stored);
    let copy = lift_clang_copy(TABLES_IR, name).expect("copy lifts");
    assert_eq!(copy.contract, Contract::Copy);
    let bc = compile_lifted(&copy, name);
    check_both_machines(&copy, &bc, name, args, param_mem, rets, stored);
}

#[test]
fn clang_c99_table_and_alloca_standard_vectors_and_copy_contract() {
    // IEEE 802.3 CRC-32 check value ("123456789" -> 0xCBF43926): first 8 bytes
    // via table-driven crc32_table_buf8, then final '9' byte via workload ref.
    let crc_buf: Vec<u32> = b"12345678".iter().map(|&b| u32::from(b)).collect();
    let mid = recant_workloads::crc32::update_block(0xffff_ffff, b"12345678");
    assert_eq!(
        !recant_workloads::crc32::update_byte(mid, b'9'),
        0xcbf4_3926
    );
    let crc_lifted = lift_clang(TABLES_IR, "crc32_table_buf8").expect("crc32_table_buf8 lifts");
    let crc_tables = crc_lifted.memory.as_ref().expect("mem").memory.tables();
    assert_eq!(crc_tables.len(), 1);
    assert_eq!(crc_tables[0].1, &recant_workloads::crc32::TABLE[..]);
    check_consume_and_copy("crc32_table_buf8", &[0xffff_ffff], &crc_buf, &[mid], &[]);

    // FIPS 197 Appendix B AES-128 SubBytes & Appendix A.1 SubWord.
    let sb_in = [
        0x19, 0x3d, 0xe3, 0xbe, 0xa0, 0xf4, 0xe2, 0x2b, 0x9a, 0xc6, 0x8d, 0x2a, 0xe9, 0xf8, 0x48,
        0x08,
    ];
    let sb_out = [
        0xd4, 0x27, 0x11, 0xae, 0xe0, 0xbf, 0x98, 0xf1, 0xb8, 0xb4, 0x5d, 0xe5, 0x1e, 0x41, 0x52,
        0x30,
    ];
    check_consume_and_copy("aes_subbytes16", &[], &sb_in, &[], &sb_out);
    check_consume_and_copy("aes_subword", &[0x093c_4fcf], &[], &[0x01eb_848a], &[]);

    // RFC 8439 §2.1.1 quarter-round inside local stack alloca column round.
    let mut st_in = [0u32; 16];
    st_in[0] = 0x1111_1111;
    st_in[4] = 0x0102_0304;
    st_in[8] = 0x9b8d_6f43;
    st_in[12] = 0x0123_4567;
    let mut st_out = [0u32; 16];
    st_out[0] = 0xea2a_92f4;
    st_out[4] = 0xcb1c_f8ce;
    st_out[8] = 0x4581_472e;
    st_out[12] = 0x5881_c4bb;
    check_consume_and_copy("chacha_col_round_local", &[], &st_in, &[], &st_out);

    // Local zero-initialized alloca with no pointer parameters.
    let r = parse_golden(TABLES_GOLDEN)
        .into_iter()
        .find(|r| r.0 == "local_zero_accum" && r.1 == [1, 2])
        .expect("local_zero_accum row");
    check_consume_and_copy("local_zero_accum", &r.1, &r.2, &r.3, &r.4);
}

#[test]
fn clang_c99_table_and_alloca_refusals_fail_closed_by_name() {
    check_refusals(TABLES_REFUSED_IR);
}

fn native_harness(s: &Scratch) -> PathBuf {
    s.file("tables.c", TABLE_KERNELS);
    let harness = r#"#include <stdio.h>
#include <string.h>
#include "tables.c"
int main(void) {
  char f[64]; unsigned long a[16];
  while (scanf("%63s %lx %lx %lx %lx %lx %lx %lx %lx %lx %lx %lx %lx %lx %lx %lx %lx",
               f,&a[0],&a[1],&a[2],&a[3],&a[4],&a[5],&a[6],&a[7],
               &a[8],&a[9],&a[10],&a[11],&a[12],&a[13],&a[14],&a[15]) == 17) {
    if (!strcmp(f,"crc32_table_buf8")) { uint8_t b[8]; for (int i=0;i<8;i++) b[i]=(uint8_t)a[1+i]; printf("%08lx\t-\n",(unsigned long)crc32_table_buf8((uint32_t)a[0],b)); }
    else if (!strcmp(f,"aes_subbytes16")) { uint8_t s[16]; for (int i=0;i<16;i++) s[i]=(uint8_t)a[i]; aes_subbytes16(s); printf("-\t"); for (int i=0;i<16;i++) printf("%s%08lx",i?",":"",(unsigned long)s[i]); printf("\n"); }
    else if (!strcmp(f,"aes_subword")) { printf("%08lx\t-\n",(unsigned long)aes_subword((uint32_t)a[0])); }
    else if (!strcmp(f,"wave_lut_q15")) { printf("%08lx\t-\n",(unsigned long)wave_lut_q15((uint32_t)a[0])); }
    else if (!strcmp(f,"const_key_mix")) { printf("%08lx\t-\n",(unsigned long)const_key_mix((uint32_t)a[0])); }
    else if (!strcmp(f,"chacha_col_round_local")) { uint32_t s[16]; for (int i=0;i<16;i++) s[i]=(uint32_t)a[i]; chacha_col_round_local(s); printf("-\t"); for (int i=0;i<16;i++) printf("%s%08lx",i?",":"",(unsigned long)s[i]); printf("\n"); }
    else if (!strcmp(f,"local_fir4_scratch")) { uint32_t x[4]={a[0],a[1],a[2],a[3]}, h[4]={a[4],a[5],a[6],a[7]}; printf("%08lx\t-\n",(unsigned long)local_fir4_scratch(x,h)); }
    else if (!strcmp(f,"local_zero_accum")) { printf("%08lx\t-\n",(unsigned long)local_zero_accum((uint32_t)a[0],(uint32_t)a[1])); }
  }
  return 0;
}
"#;
    let src = s.file("harness.c", harness);
    compile_native(s, &src)
}

/// Live end-to-end verification using the host's `clang` (`clang_bin`):
/// recompiles RV32IM table/alloca IR and native C99 reference binary, checks
/// exact parity against committed `.ll` fixtures and golden table, lifts every
/// kernel on R-MIR and `recant-emu` forward and backward, and checks all
/// refusal cases live.
#[test]
#[ignore = "needs clang (host C99 RV32IM parity)"]
fn live_clang_c99_tables_match_committed_ir_and_native_c() {
    let s = Scratch::new("tables", "live");
    let ir = rv32im_ir(&s, "tables.c", TABLE_KERNELS, "-march=rv32im", &[]);
    let ref_ir = rv32im_ir(&s, "tables_refused.c", TABLE_REFUSED, "-march=rv32im", &[]);
    assert_eq!(
        normalize_ir(&ir),
        normalize_ir(TABLES_IR),
        "tables_rv32im.ll drifted"
    );
    assert_eq!(
        normalize_ir(&ref_ir),
        normalize_ir(TABLES_REFUSED_IR),
        "tables_refused_rv32im.ll drifted"
    );
    let exe = native_harness(&s);
    let golden = parse_golden(TABLES_GOLDEN);
    let got = run_reference(&exe, &golden, 16);
    assert_eq!(got.len(), golden.len());
    for (name, scalar_arity, param_words, table_count, has_memory) in SPECS {
        let l = lift_clang(&ir, name).unwrap_or_else(|e| panic!("live {name} failed: {e}"));
        check_spec(&l, name, scalar_arity, param_words, table_count, has_memory);
        let b = compile_lifted(&l, name);
        for (row, (want_rets, want_stored)) in golden.iter().zip(&got).filter(|(r, _)| r.0 == name)
        {
            assert_eq!(
                (&row.3, &row.4),
                (want_rets, want_stored),
                "golden drifted at {name}"
            );
            check_both_machines(&l, &b, name, &row.1, &row.2, want_rets, want_stored);
        }
    }
    check_refusals(&ref_ir);
}
