#![doc = "Edition 2027 sources paired with independent forward and inverse C99 kernels. The scalar declarations precede memory in the flat store. Array kernels use only zero scratch scalars."]

pub(super) struct Kernel {
    pub name: &'static str,
    pub source: &'static str,
    pub reference: &'static str,
}

pub(super) const KERNELS: &[Kernel] = &[
    Kernel {
        name: "ARX Feistel",
        source: "arx.rc",
        reference: r#"
static uint32_t rol(uint32_t x, unsigned k) {
    return (x << k) | (x >> (32 - k));
}
static void ref_f(uint32_t *v) {
    v[0] ^= rol(v[1] + v[2], 7);
    v[1] ^= rol(v[0] + v[3], 11);
}
static void ref_b(uint32_t *v) {
    v[1] ^= rol(v[0] + v[3], 11);
    v[0] ^= rol(v[1] + v[2], 7);
}
"#,
    },
    Kernel {
        name: "SIMD u32x4",
        source: "simd.rc",
        reference: r#"
static void ref_f(uint32_t *v) {
    (void)v;
    uint32_t *a = rc_m, *b = a + 4;
    for (unsigned i = 0; i < 4; ++i) a[i] += b[i];
    uint32_t first = a[0];
    a[0] = a[1]; a[1] = a[2]; a[2] = a[3]; a[3] = first;
    for (unsigned i = 0; i < 4; ++i) b[i] ^= a[i];
}
static void ref_b(uint32_t *v) {
    (void)v;
    uint32_t *a = rc_m, *b = a + 4;
    for (unsigned i = 0; i < 4; ++i) b[i] ^= a[i];
    uint32_t last = a[3];
    a[3] = a[2]; a[2] = a[1]; a[1] = a[0]; a[0] = last;
    for (unsigned i = 0; i < 4; ++i) a[i] -= b[i];
}
"#,
    },
    Kernel {
        name: "Q16 FIR (4 taps)",
        source: "fir.rc",
        reference: r#"
static uint32_t dot(const uint32_t *v) {
    uint32_t sum = 0;
    for (unsigned i = 1; i <= 4; ++i) {
        int64_t p = (int64_t)(int32_t)v[i] * (int32_t)v[i + 4];
        sum += (uint32_t)((uint64_t)(p + 32768) >> 16);
    }
    return sum;
}
static void ref_f(uint32_t *v) { v[0] += dot(v); }
static void ref_b(uint32_t *v) { v[0] -= dot(v); }
"#,
    },
    Kernel {
        name: "Q32 multiply-add",
        source: "q32.rc",
        reference: r#"
static uint64_t word(const uint32_t *p) {
#if defined(__BYTE_ORDER__) && defined(__ORDER_LITTLE_ENDIAN__) && __BYTE_ORDER__ == __ORDER_LITTLE_ENDIAN__
    uint64_t x;
    memcpy(&x, p, sizeof x);
    return x;
#else
    return p[0] | ((uint64_t)p[1] << 32);
#endif
}
static uint64_t rounded(const uint32_t *v) {
#if defined(__SIZEOF_INT128__)
    __extension__ typedef __int128 wide;
    __extension__ typedef unsigned __int128 bits;
    wide p = (wide)(int64_t)word(v + 2) * (int64_t)word(v + 4);
    return (uint64_t)((bits)(p + 0x80000000u) >> 32);
#else
    uint64_t al = v[2], bl = v[4];
    uint64_t ah = (uint64_t)(int64_t)(int32_t)v[3];
    uint64_t bh = (uint64_t)(int64_t)(int32_t)v[5];
    return ((al * bl + 0x80000000u) >> 32) + al * bh + ah * bl + (ah * bh << 32);
#endif
}
static void put(uint32_t *v, uint64_t x) {
#if defined(__BYTE_ORDER__) && defined(__ORDER_LITTLE_ENDIAN__) && __BYTE_ORDER__ == __ORDER_LITTLE_ENDIAN__
    memcpy(v, &x, sizeof x);
#else
    v[0] = (uint32_t)x; v[1] = (uint32_t)(x >> 32);
#endif
}
static void ref_f(uint32_t *v) { put(v, word(v) + rounded(v)); }
static void ref_b(uint32_t *v) { put(v, word(v) - rounded(v)); }
"#,
    },
    Kernel {
        name: "Prefix sum (16 words)",
        source: "prefix.rc",
        reference: r#"
static void ref_f(uint32_t *v) {
    (void)v;
    for (unsigned i = 1; i < 16; ++i) rc_m[i] += rc_m[i - 1];
}
static void ref_b(uint32_t *v) {
    (void)v;
    for (unsigned i = 15; i > 0; --i) rc_m[i] -= rc_m[i - 1];
}
"#,
    },
    Kernel {
        name: "Haar (2 levels)",
        source: "haar.rc",
        reference: r#"
static uint32_t half(uint32_t d) {
#if defined(__GNUC__)
    return (uint32_t)((int32_t)d >> 1);
#else
    return (d >> 1) | (d & 0x80000000u);
#endif
}
static void ref_f(uint32_t *v) {
    v[1] -= v[0]; v[0] += half(v[1]);
    v[3] -= v[2]; v[2] += half(v[3]);
    v[2] -= v[0]; v[0] += half(v[2]);
}
static void ref_b(uint32_t *v) {
    v[0] -= half(v[2]); v[2] += v[0];
    v[2] -= half(v[3]); v[3] += v[2];
    v[0] -= half(v[1]); v[1] += v[0];
}
"#,
    },
];
