//! C99 `struct` pointer parameters and multi-function `static` helper kernels
//! through the clang front (#4, #51, #53): real C99 struct kernels compiled by
//! clang for RV32IM (`clang -std=c99 -O1 --target=riscv32 -march=rv32im -S
//! -emit-llvm`) and natively (`clang -std=c99 -O0`) for compiled-C ground truth.
//!
//! Default Tier 1 tests run offline on every CI host (including hosts without
//! `clang`) against the committed real clang `.ll` and compiled-C golden
//! fixtures under `tests/data/clang_c99/`. Live `clang` verification stays
//! inside `#[ignore = "needs clang (host C99 RV32IM parity)"]`.

#[path = "support/clang_c99_mem.rs"]
mod clang_mem;
#[path = "support/clang_c99.rs"]
mod clang_support;

use clang_mem::{check_mem, parse_golden, run_reference};
use clang_support::{Scratch, compile_native, normalize_ir, refused, rv32im_ir};
use recant_lift::{Contract, Lifted, lift_clang, lift_clang_copy};
use std::path::PathBuf;

const STRUCT_KERNELS: &str = r#"#include <stdint.h>
typedef struct { int32_t kp, ki, kd, integral, prev_err, out_min, out_max; } pid_state_t;
static int32_t clamp_i32(int32_t x, int32_t lo, int32_t hi) { if (x < lo) return lo; if (x > hi) return hi; return x; }
int32_t pid_step_q15(pid_state_t st[static restrict 1], int32_t setpoint, int32_t meas) {
  int32_t err = setpoint - meas, deriv = err - st->prev_err;
  int32_t integ = clamp_i32(st->integral + err, st->out_min, st->out_max);
  st->integral = integ; st->prev_err = err;
  int32_t p = (st->kp * err) >> 15, i = (st->ki * integ) >> 15, d = (st->kd * deriv) >> 15;
  return clamp_i32(p + i + d, st->out_min, st->out_max);
}
typedef struct { uint32_t s[4]; } qr_state_t;
static uint32_t rotl32(uint32_t v, unsigned n) { return (v << n) | (v >> (32u - n)); }
void chacha_qr_struct(qr_state_t st[static restrict 1]) {
  uint32_t a = st->s[0], b = st->s[1], c = st->s[2], d = st->s[3];
  a += b; d = rotl32(d ^ a, 16); c += d; b = rotl32(b ^ c, 12);
  a += b; d = rotl32(d ^ a, 8);  c += d; b = rotl32(b ^ c, 7);
  st->s[0] = a; st->s[1] = b; st->s[2] = c; st->s[3] = d;
}
typedef struct { uint32_t crc, count; } crc_ctx_t;
static uint32_t crc32_step(uint32_t crc, uint8_t byte) {
  crc ^= (uint32_t)byte;
  for (int j = 0; j < 8; j++) crc = (crc >> 1) ^ (0xEDB88320u & (0u - (crc & 1u)));
  return crc;
}
uint32_t crc32_ctx_buf4(crc_ctx_t ctx[static restrict 1], const uint8_t buf[static restrict 4]) {
  uint32_t c = ctx->crc;
  for (int i = 0; i < 4; i++) c = crc32_step(c, buf[i]);
  ctx->crc = c; ctx->count += 4u;
  return c;
}
typedef struct { int16_t h[4]; int32_t bias; uint32_t shift; } fir4_cfg_t;
int32_t fir4_ctx_q15(const fir4_cfg_t cfg[static restrict 1], const int16_t x[static restrict 4]) {
  int32_t acc = cfg->bias; uint32_t sh = cfg->shift & 15u;
  for (int i = 0; i < 4; i++) { int32_t p = (int32_t)x[i] * (int32_t)cfg->h[i]; acc += p >> sh; }
  return acc;
}
typedef struct { int32_t x; uint32_t y; int16_t tag; uint16_t flags; } vec2_t;
void vec2_mix(vec2_t v[static restrict 1], uint32_t k0, uint32_t k1) {
  uint32_t ux = (uint32_t)v->x ^ k0, uy = v->y + k1;
  v->x = (int32_t)(ux + rotl32(uy, 5)); v->y = uy ^ rotl32(ux, 11);
  v->tag = (int16_t)((uint16_t)v->tag + (uint16_t)(k0 & 0xffu));
  v->flags = (uint16_t)(v->flags ^ (uint16_t)(k1 & 0xffffu));
}
typedef struct { uint32_t a, b; } pair_t;
typedef struct { pair_t p; uint32_t tag; } inner_t;
typedef struct { inner_t lanes[4]; uint32_t salt; } outer_t;
void nested_pair_xor(outer_t o[static restrict 1]) {
  uint32_t s = o->salt, acc = 0;
  for (int i = 0; i < 4; i++) {
    uint32_t v = o->lanes[i].p.a ^ (o->lanes[i].p.b + s);
    o->lanes[i].p.a = v; o->lanes[i].tag ^= rotl32(v, 5); acc ^= o->lanes[i].tag;
  }
  o->salt = rotl32(s, 7) ^ acc;
}
"#;

const STRUCT_REFUSED: &str = r#"#include <stdint.h>
typedef struct { uint32_t a, b; } plain_s_t;
typedef struct { float x; uint32_t y; } float_s_t;
typedef struct { uint32_t *p; uint32_t y; } ptr_s_t;
typedef struct __attribute__((packed)) { uint8_t tag; uint32_t val; } packed_s_t;
typedef struct { packed_s_t items[2]; } packed_arr_s_t;
typedef struct { uint32_t arr[4]; uint32_t tail; } arr_tail_s_t;
typedef struct { volatile uint32_t v; uint32_t y; } vol_s_t;
extern uint32_t ext_helper(uint32_t x);
uint32_t no_restrict_struct(const plain_s_t s[static 1]) { return s->a + s->b; }
uint32_t restrict_no_static_struct(const plain_s_t *restrict s) { return s->a + s->b; }
uint32_t float_field_struct(const float_s_t s[static restrict 1]) { return (uint32_t)s->x + s->y; }
uint32_t ptr_field_struct(const ptr_s_t s[static restrict 1]) { return *s->p + s->y; }
uint32_t packed_struct(const packed_arr_s_t s[static restrict 1]) {
  uint32_t acc = 0; for (int i = 0; i < 2; i++) acc += (uint32_t)s->items[i].tag + s->items[i].val; return acc;
}
uint32_t oob_struct_array(const arr_tail_s_t s[static restrict 1]) {
  uint32_t acc = 0; for (int i = 0; i < 5; i++) acc += s->arr[i]; return acc;
}
uint32_t volatile_struct_field(const vol_s_t s[static restrict 1]) { return s->v + s->y; }
uint32_t atomic_struct_field(const plain_s_t s[static restrict 1]) { return __atomic_load_n(&s->a, __ATOMIC_RELAXED) + s->b; }
uint32_t extern_call_in_struct_fn(const plain_s_t s[static restrict 1]) { return ext_helper(s->a) + s->b; }
uint32_t valid_struct_neighbor(const plain_s_t s[static restrict 1]) { return s->a ^ s->b; }
"#;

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
    refused(ir, "ptr_field_struct", "no allowed shape", "load ptr");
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
    let golden = parse_golden(STRUCTS_GOLDEN);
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

fn native_harness(s: &Scratch) -> PathBuf {
    s.file("structs.c", STRUCT_KERNELS);
    let harness = r#"#include <stdio.h>
#include <string.h>
#include "structs.c"
int main(void) {
  char f[64]; unsigned long a[16];
  while (scanf("%63s %lx %lx %lx %lx %lx %lx %lx %lx %lx %lx %lx %lx %lx %lx %lx %lx",
               f,&a[0],&a[1],&a[2],&a[3],&a[4],&a[5],&a[6],&a[7],
               &a[8],&a[9],&a[10],&a[11],&a[12],&a[13],&a[14],&a[15]) == 17) {
    if (!strcmp(f,"pid_step_q15")) { pid_state_t st={(int32_t)a[2],(int32_t)a[3],(int32_t)a[4],(int32_t)a[5],(int32_t)a[6],(int32_t)a[7],(int32_t)a[8]}; int32_t r=pid_step_q15(&st,(int32_t)a[0],(int32_t)a[1]); printf("%08lx\t%08lx,%08lx\n",(unsigned long)(uint32_t)r,(unsigned long)(uint32_t)st.integral,(unsigned long)(uint32_t)st.prev_err); }
    else if (!strcmp(f,"chacha_qr_struct")) { qr_state_t st={{(uint32_t)a[0],(uint32_t)a[1],(uint32_t)a[2],(uint32_t)a[3]}}; chacha_qr_struct(&st); printf("-\t%08lx,%08lx,%08lx,%08lx\n",(unsigned long)st.s[0],(unsigned long)st.s[1],(unsigned long)st.s[2],(unsigned long)st.s[3]); }
    else if (!strcmp(f,"crc32_ctx_buf4")) { crc_ctx_t ctx={(uint32_t)a[0],(uint32_t)a[1]}; uint8_t b[4]={(uint8_t)a[2],(uint8_t)a[3],(uint8_t)a[4],(uint8_t)a[5]}; uint32_t r=crc32_ctx_buf4(&ctx,b); printf("%08lx\t%08lx,%08lx\n",(unsigned long)r,(unsigned long)ctx.crc,(unsigned long)ctx.count); }
    else if (!strcmp(f,"fir4_ctx_q15")) { fir4_cfg_t cfg={{(int16_t)a[0],(int16_t)a[1],(int16_t)a[2],(int16_t)a[3]},(int32_t)a[4],(uint32_t)a[6]}; int16_t x[4]={(int16_t)a[8],(int16_t)a[9],(int16_t)a[10],(int16_t)a[11]}; printf("%08lx\t-\n",(unsigned long)(uint32_t)fir4_ctx_q15(&cfg,x)); }
    else if (!strcmp(f,"vec2_mix")) { vec2_t v={(int32_t)a[2],(uint32_t)a[4],(int16_t)a[6],(uint16_t)a[7]}; vec2_mix(&v,(uint32_t)a[0],(uint32_t)a[1]); printf("-\t%08lx,%08lx,%04lx,%04lx\n",(unsigned long)(uint32_t)v.x,(unsigned long)v.y,(unsigned long)(uint16_t)v.tag,(unsigned long)v.flags); }
    else if (!strcmp(f,"nested_pair_xor")) { outer_t o={{{{(uint32_t)a[0],(uint32_t)a[1]},(uint32_t)a[2]},{{(uint32_t)a[3],(uint32_t)a[4]},(uint32_t)a[5]},{{(uint32_t)a[6],(uint32_t)a[7]},(uint32_t)a[8]},{{(uint32_t)a[9],(uint32_t)a[10]},(uint32_t)a[11]}},(uint32_t)a[12]}; nested_pair_xor(&o); printf("-\t%08lx,%08lx,%08lx,%08lx,%08lx,%08lx,%08lx,%08lx,%08lx\n",(unsigned long)o.lanes[0].p.a,(unsigned long)o.lanes[0].tag,(unsigned long)o.lanes[1].p.a,(unsigned long)o.lanes[1].tag,(unsigned long)o.lanes[2].p.a,(unsigned long)o.lanes[2].tag,(unsigned long)o.lanes[3].p.a,(unsigned long)o.lanes[3].tag,(unsigned long)o.salt); }
  }
  return 0;
}
"#;
    let src = s.file("harness.c", harness);
    compile_native(s, &src)
}

/// Live end-to-end verification using the host's `clang` (`clang_bin`):
/// recompiles RV32IM struct IR and native C99 reference binary, checks exact
/// parity against both committed `.ll` fixtures and the golden table, lifts
/// every kernel forward and backward, and checks every refusal case live.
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
    let exe = native_harness(&s);
    let golden = parse_golden(STRUCTS_GOLDEN);
    let got = run_reference(&exe, &golden, 16);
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
