//! C99 through the clang front (#4, #51): real C kernels compiled by clang
//! for RV32IM (`clang -std=c99 -O1 --target=riscv32 -march=rv32im -S -emit-llvm`)
//! and natively (`clang -std=c99 -O0`) for compiled-C ground truth.
//!
//! Default Tier 1 tests run on every CI host (including hosts without `clang`)
//! against the real clang-emitted `.ll` and compiled-C golden vectors committed
//! under `tests/data/clang_c99/`. `live_clang_c99_matches_committed_ir_and_native_c`
//! (`#[ignore]`) recompiles everything with the host's `clang` (`RECANT_CLANG`,
//! default `clang` on `PATH`) and verifies both live lifting and exact parity
//! with the committed golden vectors.

use recant_lift::wrap::FUEL;
use recant_lift::{Contract, Error, Lifted, lift_clang, lift_clang_copy};
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The kernels: real C99, no test-only shapes.
const KERNELS: &str = r#"#include <stdint.h>

uint32_t chacha_qr_d(uint32_t a, uint32_t b, uint32_t c, uint32_t d) {
  a += b; d ^= a; d = (d << 16) | (d >> 16);
  c += d; b ^= c; b = (b << 12) | (b >> 20);
  a += b; d ^= a; d = (d << 8) | (d >> 24);
  c += d; b ^= c; b = (b << 7) | (b >> 25);
  return d ^ b;
}

uint32_t crc32_byte(uint32_t crc, uint32_t byte) {
  crc ^= byte & 0xffu;
  for (int i = 0; i < 8; i++)
    crc = (crc >> 1) ^ (0xEDB88320u & (0u - (crc & 1u)));
  return crc;
}

uint32_t murmur3_fmix(uint32_t h) {
  h ^= h >> 16; h *= 0x85ebca6bu;
  h ^= h >> 13; h *= 0xc2b2ae35u;
  h ^= h >> 16;
  return h;
}

uint32_t pcg_hash(uint32_t input) {
  uint32_t state = input * 747796405u + 2891336453u;
  uint32_t word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
  return (word >> 22u) ^ word;
}

uint32_t xorshift32(uint32_t x) {
  x ^= x << 13; x ^= x >> 17; x ^= x << 5;
  return x;
}

int32_t q15_mul_sat(int32_t a, int32_t b) {
  int32_t p = (int32_t)(int16_t)a * (int32_t)(int16_t)b;
  p >>= 15;
  if (p > 32767) p = 32767;
  if (p < -32768) p = -32768;
  return p;
}

uint8_t sat_add_u8(uint8_t a, uint8_t b) {
  unsigned s = (unsigned)a + b;
  return s > 255u ? 255u : (uint8_t)s;
}

int16_t abs_diff_i16(int16_t a, int16_t b) {
  int d = a - b;
  return (int16_t)(d < 0 ? -d : d);
}

uint32_t isqrt(uint32_t n) {
  uint32_t r = 0, bit = 1u << 30;
  while (bit > n) bit >>= 2;
  while (bit) {
    if (n >= r + bit) { n -= r + bit; r = (r >> 1) + bit; } else r >>= 1;
    bit >>= 2;
  }
  return r;
}

uint32_t popcnt(uint32_t x) {
  uint32_t c = 0;
  for (int i = 0; i < 32; i++) c += (x >> i) & 1u;
  return c;
}

uint32_t collatz_step(uint32_t x) { return (x & 1u) ? 3u * x + 1u : x / 2u; }

uint32_t gcd(uint32_t a, uint32_t b) {
  while (b) { uint32_t t = a % b; a = b; b = t; }
  return a;
}
"#;

/// Each kernel: its name, and the C call of it on `a[0..]` (`unsigned
/// long` words) as a `uint32_t`, the result's bits zero-extended.
const CALLS: [(&str, &str); 12] = [
    ("chacha_qr_d", "chacha_qr_d(a[0], a[1], a[2], a[3])"),
    ("crc32_byte", "crc32_byte(a[0], a[1])"),
    ("murmur3_fmix", "murmur3_fmix(a[0])"),
    ("pcg_hash", "pcg_hash(a[0])"),
    ("xorshift32", "xorshift32(a[0])"),
    (
        "q15_mul_sat",
        "(uint32_t)q15_mul_sat((int32_t)a[0], (int32_t)a[1])",
    ),
    ("sat_add_u8", "sat_add_u8((uint8_t)a[0], (uint8_t)a[1])"),
    (
        "abs_diff_i16",
        "(uint16_t)abs_diff_i16((int16_t)a[0], (int16_t)a[1])",
    ),
    ("isqrt", "isqrt(a[0])"),
    ("popcnt", "popcnt(a[0])"),
    ("collatz_step", "collatz_step(a[0])"),
    ("gcd", "gcd(a[0], a[1])"),
];

/// A scratch directory under the system temp dir, removed on drop.
struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("recant-clang-c99-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("the scratch directory");
        Scratch(d)
    }
    fn file(&self, name: &str, text: &str) -> PathBuf {
        let p = self.0.join(name);
        std::fs::write(&p, text).expect("a scratch file");
        p
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The host's clang.
fn clang() -> Command {
    Command::new(recant_lift::clang::clang_bin())
}

/// Normalize host/scratch paths in LLVM module headers and `!DIFile` entries
/// while keeping all instructions, attributes, metadata, and checksums intact.
fn normalize_ir(ir: &str) -> String {
    ir.lines()
        .map(|l| {
            if l.starts_with("; ModuleID = ") {
                "; ModuleID = <path>".to_string()
            } else if l.starts_with("source_filename = ") {
                "source_filename = \"<path>\"".to_string()
            } else if let Some((head, tail)) = l.split_once("!DIFile(filename: \"")
                && let Some((_, rest)) = tail.split_once("\", directory: \"")
                && let Some((_, after_dir)) = rest.split_once('"')
            {
                format!("{head}!DIFile(filename: \"<path>\", directory: \"<dir>\"{after_dir}")
            } else {
                l.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Run `cmd`; panic with its stderr when it fails.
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

/// The RV32IM IR clang writes for C source `c` (`extra` flags after
/// `-march`).
fn rv32im_ir(s: &Scratch, c: &str, march: &str, extra: &[&str]) -> String {
    let src = s.file("k.c", c);
    let ll = s.0.join("k.ll");
    let mut cmd = clang();
    cmd.args([
        "-std=c99",
        "-O1",
        "--target=riscv32",
        march,
        "-S",
        "-emit-llvm",
    ]);
    cmd.args(extra).arg(&src).arg("-o").arg(&ll);
    ok(cmd);
    std::fs::read_to_string(&ll).expect("the IR")
}

/// The native reference executable of [`KERNELS`]: it reads lines
/// `name a0 a1 a2 a3` (hex) and prints each call's result (hex).
fn native(s: &Scratch) -> PathBuf {
    s.file("kernels.c", KERNELS);
    let mut h = String::from(
        "#include <stdio.h>\n#include <string.h>\n#include \"kernels.c\"\nint main(void) {\n  char f[64]; unsigned long a[4];\n  while (scanf(\"%63s %lx %lx %lx %lx\", f, &a[0], &a[1], &a[2], &a[3]) == 5) {\n    uint32_t r = 0;\n",
    );
    for (name, call) in CALLS {
        h.push_str(&format!("    if (!strcmp(f, \"{name}\")) r = {call};\n"));
    }
    h.push_str("    printf(\"%08lx\\n\", (unsigned long)r);\n  }\n  return 0;\n}\n");
    let src = s.file("harness.c", &h);
    let exe = s.0.join("harness");
    let mut cmd = clang();
    cmd.args(["-std=c99", "-O0", "-Wall", "-Werror"]);
    cmd.arg(&src).arg("-o").arg(&exe);
    ok(cmd);
    exe
}

/// The compiled C's result for each `(name, args)` of `calls`.
fn reference(exe: &Path, calls: &[(&str, Vec<u32>)]) -> Vec<u32> {
    let mut child = Command::new(exe)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("the reference executable");
    let mut input = String::new();
    for (name, args) in calls {
        let mut a = args.clone();
        a.resize(4, 0);
        input.push_str(&format!(
            "{name} {:x} {:x} {:x} {:x}\n",
            a[0], a[1], a[2], a[3]
        ));
    }
    std::io::Write::write_all(child.stdin.as_mut().expect("stdin"), input.as_bytes())
        .expect("the inputs");
    let out = child.wait_with_output().expect("the outputs");
    assert!(out.status.success(), "the reference executable failed");
    let text = String::from_utf8(out.stdout).expect("utf-8");
    let r: Vec<u32> = text
        .lines()
        .map(|l| u32::from_str_radix(l, 16).expect("a hex word"))
        .collect();
    assert_eq!(r.len(), calls.len(), "one result per call");
    r
}

/// `n` deterministic words (splitmix64 from `seed`), after edge words.
fn words(n: usize, seed: u64) -> Vec<u32> {
    let mut out = vec![0, 1, 2, 3, 0x7fff, 0x8000, 0xffff, 0x7fff_ffff, 0x8000_0000];
    out.extend([0xffff_fffe, 0xffff_ffff, 0xdead_beef, 0x0102_0304]);
    let mut s = seed;
    while out.len() < n {
        s = s.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = s;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        out.push((z ^ (z >> 31)) as u32);
    }
    out
}

/// The low `w` bits.
fn mask(v: u32, w: u32) -> u32 {
    if w >= 32 { v } else { v & ((1 << w) - 1) }
}

/// Run `l` forward from `args` and backward from its end: the end store
/// holds `want` in the output and every other variable as the contract
/// says; the backward run gives the start store back.
fn check(l: &Lifted, name: &str, args: &[u32], want: u32) {
    let c = l.checked().expect("a checked module");
    assert_eq!(recant_mir::park::check(&c), Ok(()), "{name}: park flags");
    let start = l.store(args);
    let end = run(&c, Dir::Forward, FUEL, 1 << 20, &start)
        .unwrap_or_else(|s| panic!("{name}{args:x?}: forward stopped: {s}"));
    let mut expect = match l.contract {
        Contract::Copy => start.clone(),
        Contract::Consume => vec![0; start.len()],
    };
    assert_eq!(l.outputs.len(), 1, "{name}: one result word");
    expect[l.outputs[0]] = mask(want, l.out_widths[0]);
    assert_eq!(end, expect, "{name}{args:x?}: forward end");
    let back = run(&c, Dir::Backward, FUEL, 1 << 20, &end)
        .unwrap_or_else(|s| panic!("{name}{args:x?}: backward stopped: {s}"));
    assert_eq!(
        back, start,
        "{name}{args:x?}: backward end restores the input"
    );
}

const REFUSED_C: &str = r#"#include <stdint.h>
#include <stdarg.h>
float fmul(float a, float b) { return a * b; }
int to_int(double x) { return (int)(x * 2.0); }
int vsum(int n, ...) {
  va_list ap; va_start(ap, n); int s = 0;
  for (int i = 0; i < n; i++) s += va_arg(ap, int);
  va_end(ap); return s;
}
int deref(int *p) { return *p + 1; }
int32_t clamp_add(int32_t a, int32_t b) {
  int64_t s = (int64_t)a + b;
  return s > INT32_MAX ? INT32_MAX : s < INT32_MIN ? INT32_MIN : (int32_t)s;
}
uint32_t mix(uint32_t x) { return x * 0x9e3779b9u; }
"#;

const KERNELS_IR: &str = include_str!("data/clang_c99/kernels_rv32im.ll");
const KERNELS_GOLDEN: &str = include_str!("data/clang_c99/kernels_golden.tsv");
const REFUSED_IR: &str = include_str!("data/clang_c99/refused_rv32im.ll");
const REFUSED_F_IR: &str = include_str!("data/clang_c99/refused_rv32imf.ll");
const REFUSED_DBG_IR: &str = include_str!("data/clang_c99/refused_dbg.ll");
const REFUSED_X86_IR: &str = include_str!("data/clang_c99/refused_x86_64.ll");

fn parse_golden() -> Vec<(String, Vec<u32>, u32)> {
    KERNELS_GOLDEN
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|line| {
            let mut parts = line.split('\t');
            let name = parts.next().expect("name").to_string();
            let args: Vec<u32> = parts
                .next()
                .expect("args")
                .split(',')
                .map(|w| u32::from_str_radix(w, 16).expect("arg hex"))
                .collect();
            let want = u32::from_str_radix(parts.next().expect("want"), 16).expect("want hex");
            (name, args, want)
        })
        .collect()
}

fn check_refusals(ir: &str, f: &str, g: &str, host: &str) {
    refused(ir, "fmul", "floating point (`float`)", "@fmul(");
    refused(ir, "to_int", "floating point (`double`)", "@to_int(");
    refused(ir, "vsum", "varargs (`...`)", "@vsum(");
    refused(ir, "deref", "pointer parameter `%0`", "@deref(");
    refused(
        ir,
        "clamp_add",
        "intrinsic `llvm.sadd.sat`",
        "@llvm.sadd.sat",
    );
    assert!(lift_clang(ir, "mix").is_ok(), "an integer neighbour lifts");
    refused(f, "mix", "not RV32IM (feature `+f`)", "attributes #");
    refused(g, "mix", "debug info", "!dbg");
    refused(host, "mix", "not RV32IM's", "target datalayout");
}

/// Every kernel lifts from the committed clang-emitted RV32IM IR, computes the
/// compiled C's golden result on all 48 inputs each, and runs back to its
/// input. The unchanged rustc path refuses clang's text.
#[test]
fn clang_c99_kernels_lift_and_match_compiled_c() {
    let golden = parse_golden();
    assert_eq!(golden.len(), CALLS.len() * 48);
    let mut checked = 0usize;
    for (name, _) in CALLS {
        let l =
            lift_clang(KERNELS_IR, name).unwrap_or_else(|e| panic!("{name} does not lift: {e}"));
        assert!(
            recant_lift::lift(KERNELS_IR, name).is_err(),
            "{name}: the rustc gate takes clang's text"
        );
        let rows: Vec<_> = golden.iter().filter(|(n, _, _)| n == name).collect();
        assert_eq!(rows.len(), 48, "{name}: 48 golden inputs");
        for (_, args, want) in rows {
            check(&l, name, args, *want);
            checked += 1;
        }
    }
    assert_eq!(checked, CALLS.len() * 48);
}

/// RFC 8439 §2.1.1's quarter-round vector on the committed clang RV32IM IR,
/// under both the consume and copy contracts.
#[test]
fn clang_chacha_quarter_round_meets_the_rfc_vector() {
    let input = vec![0x1111_1111, 0x0102_0304, 0x9b8d_6f43, 0x0123_4567];
    // d = 0x5881c4bb and b = 0xcb1cf8ce after the round
    let want = 0x5881_c4bb ^ 0xcb1c_f8ce;
    let l = lift_clang(KERNELS_IR, "chacha_qr_d").expect("lifts");
    check(&l, "chacha_qr_d", &input, want);
    let copy = lift_clang_copy(KERNELS_IR, "chacha_qr_d").expect("lifts under the copy contract");
    assert_eq!(copy.contract, Contract::Copy);
    check(&copy, "chacha_qr_d", &input, want);
}

/// The refusal of `name` in module `ir`: an `Unsupported` naming `want`,
/// at a clang line that holds `at`.
fn refused(ir: &str, name: &str, want: &str, at: &str) {
    match lift_clang(ir, name) {
        Ok(_) => panic!("{name}: lifted"),
        Err(e @ Error::Unsupported { line, .. }) => {
            assert!(e.to_string().contains(want), "{name}: {e}");
            let l = ir.lines().nth(line.wrapping_sub(1)).unwrap_or_default();
            assert!(l.contains(at), "{name}: line {line} `{l}` lacks `{at}`");
        }
        Err(e) => panic!("{name}: {e}"),
    }
}

/// C outside the subset, compiled by clang, is refused by name.
#[test]
fn clang_constructs_outside_the_subset_are_refused() {
    check_refusals(REFUSED_IR, REFUSED_F_IR, REFUSED_DBG_IR, REFUSED_X86_IR);
}

/// Live end-to-end verification using the host's `clang` (`RECANT_CLANG`):
/// recompiles both RV32IM IR and the native C99 reference binary, verifies
/// bit-for-bit parity with the committed golden table, lifts every kernel
/// forward and backward, and checks all refusal cases live.
#[test]
#[ignore = "needs clang with riscv32 target; run with --ignored"]
fn live_clang_c99_matches_committed_ir_and_native_c() {
    let s = Scratch::new("live");
    let ir = rv32im_ir(&s, KERNELS, "-march=rv32im", &[]);
    assert_eq!(
        normalize_ir(&ir),
        normalize_ir(KERNELS_IR),
        "committed kernels_rv32im.ll drifted from live clang"
    );
    let exe = native(&s);
    let golden = parse_golden();
    let mut flat_idx = 0usize;
    for (k, (name, _)) in CALLS.iter().enumerate() {
        let l = lift_clang(&ir, name).unwrap_or_else(|e| panic!("{name} does not lift: {e}"));
        let arity = l.inputs.len();
        let w = words(48, 17 + k as u64);
        let calls: Vec<(&str, Vec<u32>)> = (0..w.len())
            .map(|i| {
                let args = (0..arity).map(|j| mask(w[(i * 7 + j * 13) % w.len()], l.inputs[j]));
                (*name, args.collect())
            })
            .collect();
        let want = reference(&exe, &calls);
        for ((_, args), r) in calls.iter().zip(&want) {
            assert_eq!(
                (&golden[flat_idx].0, &golden[flat_idx].1, golden[flat_idx].2),
                (&(*name).to_string(), args, *r),
                "committed golden vector drifted from live clang C99 at {name}"
            );
            check(&l, name, args, *r);
            flat_idx += 1;
        }
    }
    assert_eq!(flat_idx, golden.len());
    let rfc_in = vec![0x1111_1111, 0x0102_0304, 0x9b8d_6f43, 0x0123_4567];
    let rfc_want = 0x5881_c4bb ^ 0xcb1c_f8ce;
    assert_eq!(
        reference(&exe, &[("chacha_qr_d", rfc_in.clone())]),
        [rfc_want]
    );
    check(
        &lift_clang(&ir, "chacha_qr_d").expect("live rfc"),
        "chacha_qr_d",
        &rfc_in,
        rfc_want,
    );

    let r_ir = rv32im_ir(&s, REFUSED_C, "-march=rv32im", &[]);
    let r_f = rv32im_ir(&s, REFUSED_C, "-march=rv32imf", &[]);
    let r_g = rv32im_ir(&s, REFUSED_C, "-march=rv32im", &["-g"]);
    let r_host = {
        let src = s.file("h.c", REFUSED_C);
        let ll = s.0.join("h.ll");
        let mut cmd = clang();
        cmd.args([
            "-std=c99",
            "-O1",
            "-S",
            "-emit-llvm",
            "--target=x86_64-unknown-linux-gnu",
        ]);
        cmd.arg(&src).arg("-o").arg(&ll);
        ok(cmd);
        std::fs::read_to_string(&ll).expect("the IR")
    };
    assert_eq!(
        normalize_ir(&r_ir),
        normalize_ir(REFUSED_IR),
        "committed refused_rv32im.ll drifted from live clang"
    );
    assert_eq!(
        normalize_ir(&r_f),
        normalize_ir(REFUSED_F_IR),
        "committed refused_rv32imf.ll drifted from live clang"
    );
    assert_eq!(
        normalize_ir(&r_g),
        normalize_ir(REFUSED_DBG_IR),
        "committed refused_dbg.ll drifted from live clang"
    );
    assert_eq!(
        normalize_ir(&r_host),
        normalize_ir(REFUSED_X86_IR),
        "committed refused_x86_64.ll drifted from live clang"
    );
    check_refusals(&r_ir, &r_f, &r_g, &r_host);
}
