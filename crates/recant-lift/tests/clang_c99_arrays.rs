//! C99 `restrict` pointers & fixed-length array kernels through the clang front
//! (#4, #51, #53): real C99 `[static restrict N]` kernels compiled by clang for
//! RV32IM (`clang -std=c99 -O1 --target=riscv32 -march=rv32im -S -emit-llvm`)
//! and natively (`clang -std=c99 -O0`) for compiled-C ground truth.
//!
//! Default Tier 1 tests run offline on every CI host (including hosts without
//! `clang`) against the committed real clang `.ll` and compiled-C golden
//! fixtures under `tests/data/clang_c99/`. Live `clang` verification stays
//! inside `#[ignore = "needs clang..."]`.

use recant_lift::wrap::FUEL;
use recant_lift::{Contract, Error, Lifted, lift_clang, lift_clang_copy};
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const ARRAY_KERNELS: &str = r#"#include <stdint.h>

uint32_t dot4(const uint32_t a[static restrict 4], const uint32_t b[static restrict 4]) {
  uint32_t s = 0;
  for (int i = 0; i < 4; i++) s += a[i] * b[i];
  return s;
}

int32_t fir4_q15(const int16_t x[static restrict 4], const int16_t h[static restrict 4]) {
  int32_t acc = 0;
  for (int i = 0; i < 4; i++) {
    int32_t p = (int32_t)x[i] * (int32_t)h[i];
    acc += p >> 15;
  }
  return acc;
}

uint32_t crc32_buf4(uint32_t crc, const uint8_t buf[static restrict 4]) {
  for (int i = 0; i < 4; i++) {
    crc ^= (uint32_t)buf[i];
    for (int j = 0; j < 8; j++) {
      crc = (crc >> 1) ^ (0xEDB88320u & (0u - (crc & 1u)));
    }
  }
  return crc;
}

uint32_t sum8(const uint32_t a[static restrict 8]) {
  uint32_t s = 0;
  for (int i = 0; i < 8; i++) s += a[i];
  return s;
}

void chacha_qr_buf(uint32_t s[static restrict 4]) {
  uint32_t a = s[0], b = s[1], c = s[2], d = s[3];
  a += b; d ^= a; d = (d << 16) | (d >> 16);
  c += d; b ^= c; b = (b << 12) | (b >> 20);
  a += b; d ^= a; d = (d << 8) | (d >> 24);
  c += d; b ^= c; b = (b << 7) | (b >> 25);
  s[0] = a; s[1] = b; s[2] = c; s[3] = d;
}

void rev4(uint32_t a[static restrict 4]) {
  uint32_t t0 = a[0], t1 = a[1];
  a[0] = a[3]; a[3] = t0;
  a[1] = a[2]; a[2] = t1;
}

void xor_mask4(uint32_t dst[static restrict 4], const uint32_t key[static restrict 4]) {
  for (int i = 0; i < 4; i++) dst[i] ^= key[i];
}

uint32_t indexed_lut4(const uint32_t a[static restrict 4], uint32_t idx) {
  return a[idx & 3u];
}
"#;

const ARRAY_REFUSED: &str = r#"#include <stdint.h>

uint32_t plain_ptr(const uint32_t *p) { return p[0] + p[1]; }
uint32_t decayed_arr(const uint32_t a[4]) { return a[0] + a[1]; }
uint32_t restrict_no_static(const uint32_t *restrict p) { return p[0] + p[1]; }
uint32_t static_no_restrict(const uint32_t a[static 4]) { return a[0] + a[1]; }
uint32_t volatile_arr(const volatile uint32_t a[static restrict 4]) { return a[0] + a[1]; }
uint32_t atomic_arr(const uint32_t a[static restrict 4]) { return __atomic_load_n(&a[0], __ATOMIC_RELAXED); }
uint32_t oob_const(const uint32_t a[static restrict 4]) { return a[4]; }
uint32_t oob_loop(const uint32_t a[static restrict 4]) {
  uint32_t s = 0;
  for (int i = 0; i < 5; i++) s += a[i];
  return s;
}
uint32_t unbounded_idx(const uint32_t a[static restrict 4], uint32_t i) { return a[i]; }
uint32_t unbounded_loop(const uint32_t a[static restrict 4], uint32_t n) {
  uint32_t s = 0;
  for (uint32_t i = 0; i < n; i++) s += a[i];
  return s;
}
uint32_t *ret_ptr(uint32_t a[static restrict 4]) { return &a[1]; }
uint32_t valid_neighbor(const uint32_t a[static restrict 4]) { return a[0] ^ a[3]; }
"#;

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

type GoldenRow = (String, Vec<u32>, Vec<u32>, Vec<u32>, Vec<u32>);

fn parse_words(s: &str) -> Vec<u32> {
    if s == "-" {
        Vec::new()
    } else {
        s.split(',')
            .map(|w| u32::from_str_radix(w, 16).expect("hex word"))
            .collect()
    }
}

fn parse_golden() -> Vec<GoldenRow> {
    ARRAYS_GOLDEN
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|line| {
            let mut p = line.split('\t');
            let name = p.next().expect("name").to_string();
            let args = parse_words(p.next().expect("args"));
            let mem = parse_words(p.next().expect("mem"));
            let rets = parse_words(p.next().expect("rets"));
            let stored = parse_words(p.next().expect("stored"));
            (name, args, mem, rets, stored)
        })
        .collect()
}

fn mask(v: u32, w: u32) -> u32 {
    if w >= 32 { v } else { v & ((1 << w) - 1) }
}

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

/// Run lifted array kernel `l` forward and backward in `recant_mir::interp`,
/// verifying scalar outputs, updated memory words, and exact start restoration.
fn check_mem(l: &Lifted, name: &str, args: &[u32], mem: &[u32], rets: &[u32], stored: &[u32]) {
    let w = l
        .memory
        .as_ref()
        .unwrap_or_else(|| panic!("{name}: expected wrapped data memory"));
    assert_eq!(mem.len() as u32, w.msize(), "{name}: msize");
    let c = recant_mir::wf::check(&w.module).expect("checked wrapped module");
    assert_eq!(recant_mir::park::check(&c), Ok(()), "{name}: park flags");
    let mut start = w.store(l, args);
    start.extend_from_slice(mem);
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
            e.extend_from_slice(mem);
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
    assert_eq!(k, stored.len(), "{name}: stored count");
    let n_rets = l.outputs.len() - stored.len();
    assert_eq!(n_rets, rets.len(), "{name}: scalar return count");
    for (j, r) in rets.iter().enumerate() {
        expect[l.outputs[j]] = mask(*r, l.out_widths[j]);
    }
    let end = run(&c, Dir::Forward, FUEL, 1 << 20, &start)
        .unwrap_or_else(|s| panic!("{name}: forward stopped: {s}"));
    assert_eq!(end, expect, "{name}: forward end");
    let back = run(&c, Dir::Backward, FUEL, 1 << 20, &end)
        .unwrap_or_else(|s| panic!("{name}: backward stopped: {s}"));
    assert_eq!(back, start, "{name}: backward restores input + memory");
}

fn refused(ir: &str, name: &str, want: &str, at: &str) {
    match lift_clang(ir, name) {
        Ok(_) => panic!("{name}: unexpectedly lifted"),
        Err(e @ Error::Unsupported { line, .. }) => {
            assert!(e.to_string().contains(want), "{name}: {e}");
            let l = ir.lines().nth(line.wrapping_sub(1)).unwrap_or_default();
            assert!(l.contains(at), "{name}: line {line} `{l}` lacks `{at}`");
        }
        Err(e) => panic!("{name}: expected Unsupported, got {e}"),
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
    let golden = parse_golden();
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

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let d = std::env::temp_dir().join(format!(
            "recant-clang-c99-arrays-{}-{tag}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("scratch dir");
        Self(d)
    }
    fn file(&self, name: &str, text: &str) -> PathBuf {
        let p = self.0.join(name);
        std::fs::write(&p, text).expect("scratch file");
        p
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn clang() -> Command {
    Command::new(recant_lift::clang::clang_bin())
}

fn ok(mut cmd: Command) {
    let out = cmd
        .output()
        .unwrap_or_else(|e| panic!("{cmd:?}: {e} (install clang)"));
    assert!(
        out.status.success(),
        "{cmd:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn rv32im_ir(s: &Scratch, name: &str, src_text: &str) -> String {
    s.file(name, src_text);
    let ll = s.0.join(format!("{name}.ll"));
    let mut cmd = clang();
    cmd.current_dir(&s.0)
        .args([
            "-std=c99",
            "-O1",
            "--target=riscv32",
            "-march=rv32im",
            "-S",
            "-emit-llvm",
            name,
            "-o",
        ])
        .arg(&ll);
    ok(cmd);
    std::fs::read_to_string(&ll).expect("IR")
}

fn native_harness(s: &Scratch) -> PathBuf {
    s.file("arrays.c", ARRAY_KERNELS);
    let harness = r#"#include <stdio.h>
#include <string.h>
#include "arrays.c"
int main(void) {
  char f[64]; unsigned long a[9];
  while (scanf("%63s %lx %lx %lx %lx %lx %lx %lx %lx %lx",
               f,&a[0],&a[1],&a[2],&a[3],&a[4],&a[5],&a[6],&a[7],&a[8]) == 10) {
    if (!strcmp(f,"dot4")) { uint32_t x[4]={a[0],a[1],a[2],a[3]}, y[4]={a[4],a[5],a[6],a[7]}; printf("%08lx\t-\n",(unsigned long)dot4(x,y)); }
    else if (!strcmp(f,"fir4_q15")) { int16_t x[4]={(int16_t)a[0],(int16_t)a[1],(int16_t)a[2],(int16_t)a[3]}, h[4]={(int16_t)a[4],(int16_t)a[5],(int16_t)a[6],(int16_t)a[7]}; printf("%08lx\t-\n",(unsigned long)(uint32_t)fir4_q15(x,h)); }
    else if (!strcmp(f,"crc32_buf4")) { uint8_t b[4]={(uint8_t)a[1],(uint8_t)a[2],(uint8_t)a[3],(uint8_t)a[4]}; printf("%08lx\t-\n",(unsigned long)crc32_buf4((uint32_t)a[0],b)); }
    else if (!strcmp(f,"sum8")) { uint32_t x[8]={a[0],a[1],a[2],a[3],a[4],a[5],a[6],a[7]}; printf("%08lx\t-\n",(unsigned long)sum8(x)); }
    else if (!strcmp(f,"chacha_qr_buf")) { uint32_t q[4]={a[0],a[1],a[2],a[3]}; chacha_qr_buf(q); printf("-\t%08lx,%08lx,%08lx,%08lx\n",(unsigned long)q[0],(unsigned long)q[1],(unsigned long)q[2],(unsigned long)q[3]); }
    else if (!strcmp(f,"rev4")) { uint32_t q[4]={a[0],a[1],a[2],a[3]}; rev4(q); printf("-\t%08lx,%08lx,%08lx,%08lx\n",(unsigned long)q[0],(unsigned long)q[1],(unsigned long)q[2],(unsigned long)q[3]); }
    else if (!strcmp(f,"xor_mask4")) { uint32_t d[4]={a[0],a[1],a[2],a[3]}, k[4]={a[4],a[5],a[6],a[7]}; xor_mask4(d,k); printf("-\t%08lx,%08lx,%08lx,%08lx\n",(unsigned long)d[0],(unsigned long)d[1],(unsigned long)d[2],(unsigned long)d[3]); }
    else if (!strcmp(f,"indexed_lut4")) { uint32_t x[4]={a[1],a[2],a[3],a[4]}; printf("%08lx\t-\n",(unsigned long)indexed_lut4(x,(uint32_t)a[0])); }
  }
  return 0;
}
"#;
    let src = s.file("harness.c", harness);
    let exe = s.0.join("harness");
    let mut cmd = clang();
    cmd.args(["-std=c99", "-O0", "-Wall", "-Werror"])
        .arg(&src)
        .arg("-o")
        .arg(&exe);
    ok(cmd);
    exe
}

fn run_reference(exe: &Path, rows: &[GoldenRow]) -> Vec<(Vec<u32>, Vec<u32>)> {
    let mut child = Command::new(exe)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("reference exe");
    let mut input = String::new();
    for (name, args, mem, ..) in rows {
        let mut flat = Vec::with_capacity(9);
        flat.extend_from_slice(args);
        flat.extend_from_slice(mem);
        flat.resize(9, 0);
        input.push_str(name);
        for v in flat {
            input.push_str(&format!(" {v:x}"));
        }
        input.push('\n');
    }
    std::io::Write::write_all(child.stdin.as_mut().expect("stdin"), input.as_bytes())
        .expect("write stdin");
    let out = child.wait_with_output().expect("wait");
    assert!(out.status.success(), "reference failed");
    String::from_utf8(out.stdout)
        .expect("utf-8")
        .lines()
        .map(|l| {
            let (r, s) = l.split_once('\t').expect("tab");
            (parse_words(r), parse_words(s))
        })
        .collect()
}

/// Live end-to-end verification using the host's `clang` (`RECANT_CLANG`):
/// recompiles RV32IM array IR and native C99 reference binary, checks exact
/// bit-for-bit parity against the committed golden table, lifts every kernel
/// forward and backward, and checks every refusal case live.
#[test]
#[ignore = "needs clang with riscv32 target; run with --ignored"]
fn live_clang_c99_arrays_match_committed_ir_and_native_c() {
    let s = Scratch::new("live");
    let ir = rv32im_ir(&s, "arrays.c", ARRAY_KERNELS);
    let ref_ir = rv32im_ir(&s, "arrays_refused.c", ARRAY_REFUSED);
    assert_eq!(
        ir, ARRAYS_IR,
        "committed arrays_rv32im.ll drifted from live clang"
    );
    assert_eq!(
        ref_ir, ARRAYS_REFUSED_IR,
        "committed arrays_refused_rv32im.ll drifted from live clang"
    );
    let exe = native_harness(&s);
    let golden = parse_golden();
    let got = run_reference(&exe, &golden);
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
