//! Single-source C99 native golden suite catalog and reference driver harnesses
//! (#883, #910, #51, #53, PLAYBOOK §4).
//!
//! Shared directly by `crate::clang_golden` (for `recant-clang-ir` generation
//! and drift checking) and the live C99 parity tests
//! (`tests/clang_c99_{arrays,structs,tables,loops,scalars}.rs`, `tests/support/clang_c99.rs`).

/// Shared native C99 reference compiler flags used by `recant-clang-ir` and the
/// live C99 parity tests.
pub const NATIVE_CLANG_FLAGS: [&str; 4] = ["-std=c99", "-O0", "-Wall", "-Werror"];

/// One C99 native golden TSV suite: single-source `.c`, authoritative input TSV,
/// generated golden TSV, stdin word width, and single-source C driver harness.
pub struct GoldenSuite {
    /// Short suite identifier (used for scratch subdirectories and diagnostics).
    pub name: &'static str,
    /// Single-source C99 kernel filename under `tests/data/clang_c99/`.
    pub src: &'static str,
    /// Authoritative 3-column input TSV filename under `tests/data/clang_c99/`.
    pub inputs: &'static str,
    /// Generated 5-column golden TSV filename under `tests/data/clang_c99/`.
    pub out: &'static str,
    /// Fixed number of hex input words parsed per line by [`Self::harness`].
    pub width: usize,
    /// Single-source C99 native reference driver source.
    pub harness: &'static str,
}

const ARRAYS_HARNESS: &str = r#"#include <stdio.h>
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
    else { fprintf(stderr, "unknown kernel: %s\n", f); return 1; }
  }
  return 0;
}
"#;

const STRUCTS_HARNESS: &str = r#"#include <stdio.h>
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
    else { fprintf(stderr, "unknown kernel: %s\n", f); return 1; }
  }
  return 0;
}
"#;

const TABLES_HARNESS: &str = r#"#include <stdio.h>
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
    else { fprintf(stderr, "unknown kernel: %s\n", f); return 1; }
  }
  return 0;
}
"#;

const LOOPS_HARNESS: &str = r#"#include <stdio.h>
#include <string.h>
#include "loops.c"
int main(void) {
  char f[64]; unsigned long a[18];
  while (scanf("%63s %lx %lx %lx %lx %lx %lx %lx %lx %lx %lx %lx %lx %lx %lx %lx %lx %lx %lx",
               f,&a[0],&a[1],&a[2],&a[3],&a[4],&a[5],&a[6],&a[7],&a[8],
               &a[9],&a[10],&a[11],&a[12],&a[13],&a[14],&a[15],&a[16],&a[17]) == 19) {
    if (!strcmp(f,"crc32_len16")) { uint8_t b[16]; for (int i=0;i<16;i++) b[i]=(uint8_t)a[2+i]; printf("%08lx\t-\n",(unsigned long)crc32_len16((uint32_t)a[0],b,(uint32_t)a[1])); }
    else if (!strcmp(f,"adler32_len16")) { uint8_t b[16]; for (int i=0;i<16;i++) b[i]=(uint8_t)a[2+i]; printf("%08lx\t-\n",(unsigned long)adler32_len16((uint32_t)a[0],b,(uint32_t)a[1])); }
    else if (!strcmp(f,"fletcher16_len16")) { uint8_t b[16]; for (int i=0;i<16;i++) b[i]=(uint8_t)a[1+i]; printf("%08lx\t-\n",(unsigned long)fletcher16_len16(b,(uint32_t)a[0])); }
    else if (!strcmp(f,"fnv1a_len16")) { uint8_t b[16]; for (int i=0;i<16;i++) b[i]=(uint8_t)a[1+i]; printf("%08lx\t-\n",(unsigned long)fnv1a_len16(b,(uint32_t)a[0])); }
    else if (!strcmp(f,"fir_q15_n8")) { int16_t x[8], h[8]; for (int i=0;i<8;i++) { x[i]=(int16_t)a[1+i]; h[i]=(int16_t)a[9+i]; } printf("%08lx\t-\n",(unsigned long)(uint32_t)fir_q15_n8(x,h,(uint32_t)a[0])); }
    else if (!strcmp(f,"dot_n8")) { uint32_t x[8], y[8]; for (int i=0;i<8;i++) { x[i]=(uint32_t)a[1+i]; y[i]=(uint32_t)a[9+i]; } printf("%08lx\t-\n",(unsigned long)dot_n8(x,y,(uint32_t)a[0])); }
    else if (!strcmp(f,"max_n8")) { uint32_t x[8]; for (int i=0;i<8;i++) x[i]=(uint32_t)a[1+i]; printf("%08lx\t-\n",(unsigned long)max_n8(x,(uint32_t)a[0])); }
    else { fprintf(stderr, "unknown kernel: %s\n", f); return 1; }
  }
  return 0;
}
"#;

/// C99 `restrict` array kernels native golden suite (`arrays.c`).
pub const ARRAYS_SUITE: GoldenSuite = GoldenSuite {
    name: "arrays",
    src: "arrays.c",
    inputs: "arrays_inputs.tsv",
    out: "arrays_golden.tsv",
    width: 9,
    harness: ARRAYS_HARNESS,
};

const SCALARS_HARNESS: &str = r#"#include <stdio.h>
#include <string.h>
#include "scalars.c"
int main(void) {
  char f[64]; unsigned long a[4];
  while (scanf("%63s %lx %lx %lx %lx", f,&a[0],&a[1],&a[2],&a[3]) == 5) {
    if (!strcmp(f,"divmod10_c")) { uint32_t q=(uint32_t)a[1], r=(uint32_t)a[2]; divmod10_c((uint32_t)a[0],&q,&r); printf("-\t%08lx,%08lx\n",(unsigned long)q,(unsigned long)r); }
    else if (!strcmp(f,"add_carry_c")) { uint32_t c=(uint32_t)a[3]; uint32_t s=add_carry_c((uint32_t)a[0],(uint32_t)a[1],(uint32_t)a[2],&c); printf("%08lx\t%08lx\n",(unsigned long)s,(unsigned long)c); }
    else if (!strcmp(f,"xorshift32_c")) { uint32_t st=(uint32_t)a[0]; uint32_t x=xorshift32_c(&st); printf("%08lx\t%08lx\n",(unsigned long)x,(unsigned long)st); }
    else if (!strcmp(f,"mac_q15_c")) { int32_t acc=(int32_t)(uint32_t)a[2]; mac_q15_c(&acc,(int16_t)a[0],(int16_t)a[1]); printf("-\t%08lx\n",(unsigned long)(uint32_t)acc); }
    else if (!strcmp(f,"ema_q15_c")) { int16_t acc=(int16_t)a[1]; ema_q15_c(&acc,(int16_t)a[0]); printf("-\t%08lx\n",(unsigned long)(uint16_t)acc); }
    else { fprintf(stderr, "unknown kernel: %s\n", f); return 1; }
  }
  return 0;
}
"#;

/// C99 `struct` pointer and helper kernels native golden suite (`structs.c`).
pub const STRUCTS_SUITE: GoldenSuite = GoldenSuite {
    name: "structs",
    src: "structs.c",
    inputs: "structs_inputs.tsv",
    out: "structs_golden.tsv",
    width: 16,
    harness: STRUCTS_HARNESS,
};

/// C99 `static const` table and stack `alloca` native golden suite (`tables.c`).
pub const TABLES_SUITE: GoldenSuite = GoldenSuite {
    name: "tables",
    src: "tables.c",
    inputs: "tables_inputs.tsv",
    out: "tables_golden.tsv",
    width: 16,
    harness: TABLES_HARNESS,
};

/// C99 input-bounded loops over `[static restrict CAP]` arrays native golden
/// suite (`loops.c`, #910).
pub const LOOPS_SUITE: GoldenSuite = GoldenSuite {
    name: "loops",
    src: "loops.c",
    inputs: "loops_inputs.tsv",
    out: "loops_golden.tsv",
    width: 18,
    harness: LOOPS_HARNESS,
};

/// C99 results written through `T p[static restrict 1]` scalar pointers
/// native golden suite (`scalars.c`, #51).
pub const SCALARS_SUITE: GoldenSuite = GoldenSuite {
    name: "scalars",
    src: "scalars.c",
    inputs: "scalars_inputs.tsv",
    out: "scalars_golden.tsv",
    width: 4,
    harness: SCALARS_HARNESS,
};

/// All five C99 native golden TSV suites generated by `recant-clang-ir`.
pub const SUITES: [&GoldenSuite; 5] = [
    &ARRAYS_SUITE,
    &STRUCTS_SUITE,
    &TABLES_SUITE,
    &LOOPS_SUITE,
    &SCALARS_SUITE,
];
