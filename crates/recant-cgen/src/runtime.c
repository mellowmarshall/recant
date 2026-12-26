#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define RC_ABI_VERSION 1u
#if defined(__aarch64__) || defined(_M_ARM64)
#define RC_TARGET_AARCH64 1
#else
#define RC_TARGET_AARCH64 0
#endif
typedef char rc_abi_u32_size[(sizeof(uint32_t) == 4) ? 1 : -1];
typedef char rc_abi_u64_size[(sizeof(uint64_t) == 8) ? 1 : -1];

#define RC_SCHECK 0
#define RC_SASSERT 1
#define RC_SFUEL 2
#define RC_SMEM 3
#define RC_SPARKED 4
#define RC_SNULL 5
#define RC_SHORIZON 6
#define RC_SIN 7

#if defined(__GNUC__)
#pragma GCC diagnostic ignored "-Wtautological-compare"
#define RC_NORETURN __attribute__((noreturn))
#define RC_UNUSED __attribute__((unused))
#define RC_INLINE inline __attribute__((always_inline, unused))
#define RC_HINT(c) do { if (!(c)) __builtin_unreachable(); } while (0)
#else
#define RC_NORETURN
#define RC_UNUSED
#define RC_HINT(c) ((void)0)
#define RC_INLINE inline
#endif
#if defined(__GNUC__) && !defined(__clang__)
#pragma GCC diagnostic ignored "-Wbool-compare"
#endif
#if defined(__clang__) || (defined(__GNUC__) && __GNUC__ >= 12)
#pragma GCC diagnostic ignored "-Winfinite-recursion"
#endif

#ifndef RC_MAX_STACK
#define RC_MAX_STACK 524288u
#endif
#ifndef RC_MAX_DEPTH
#define RC_MAX_DEPTH RC_MAX_STACK
#endif

#ifdef RECANT_UNCHECKED
#define RC_ASSERT(c) ((void)(0 && (c)))
#define RC_REQUIRE(c, why) ((void)(0 && (c) && (why)))
#define RC_ENTER() ((void)0)
#define RC_LEAVE() ((void)0)
#define RC_RANGE(x, lo, hi) ((void)0)
#else
#define RC_ASSERT(c) do { if (!(c)) rc_stop(RC_SASSERT); } while (0)
#define RC_REQUIRE(c, why) do { if (!(c)) rc_stop(why); } while (0)
#define RC_ENTER() rc_enter()
#define RC_LEAVE() ((void)rc_depth--)
#define RC_RANGE(x, lo, hi) RC_HINT((uint32_t)((x) - (lo)) <= (uint32_t)((hi) - (lo)))
#endif

static uint32_t *rc_m;
static uint32_t rc_msize;
static uint32_t *rc_in;
static size_t rc_in_len;
static size_t rc_in_pos;
static uint32_t *rc_out;
static size_t rc_out_len;
static size_t rc_out_cap;
static uintptr_t rc_stack_base;
static RC_UNUSED size_t rc_depth;
static int rc_bytes;

static FILE *rc_line(void)
{
    return rc_bytes ? stderr : stdout;
}

static void rc_print_out(void)
{
    size_t i;
    if (rc_out_len == 0) {
        return;
    }
    fputs(" out [", rc_line());
    for (i = 0; i < rc_out_len; i++) {
        fprintf(rc_line(), "%s%lu", i ? ", " : "", (unsigned long)rc_out[i]);
    }
    fputs("]", rc_line());
}

static RC_NORETURN void rc_stop(int why)
{
    static const char *const names[] = {
        "SCheck", "SAssert", "SFuel", "SMem", "SParked", "SNull", "SHorizon", "SIn"
    };
    fprintf(rc_line(), "stop %s", names[why]);
    rc_print_out();
    fputc('\n', rc_line());
    exit(3);
}

static RC_UNUSED void rc_enter(void)
{
    char probe;
    uintptr_t here = (uintptr_t)&probe;
    uintptr_t used = here < rc_stack_base ? rc_stack_base - here : here - rc_stack_base;
    if (used > RC_MAX_STACK || ++rc_depth > RC_MAX_DEPTH) {
        rc_stop(RC_SFUEL);
    }
}

static inline RC_UNUSED uint32_t rc_in_word(void)
{
    if (rc_in_pos == rc_in_len) {
        rc_stop(RC_SIN);
    }
    return rc_in[rc_in_pos++];
}

static inline RC_UNUSED uint32_t rc_in_end(void)
{
    return rc_in_pos == rc_in_len ? 1u : 0u;
}

static inline RC_UNUSED void rc_out_word(uint32_t w)
{
    if (rc_bytes) {
        putchar((int)(w & 0xffu));
        return;
    }
    if (rc_out_len == rc_out_cap) {
        size_t cap = rc_out_cap ? 2 * rc_out_cap : 16;
        uint32_t *grown = (uint32_t *)realloc(rc_out, cap * sizeof *rc_out);
        if (grown == NULL) {
            fputs("recant: out of memory\n", stderr);
            exit(8);
        }
        rc_out = grown;
        rc_out_cap = cap;
    }
    rc_out[rc_out_len++] = w;
}

static inline RC_UNUSED uint32_t rc_addr_sized(uint32_t a, size_t n)
{
    if (a >= n && a >= rc_msize) {
        rc_stop(RC_SMEM);
    }
    return a;
}
#define rc_addr(a) rc_addr_sized((a), RC_MSIZE)

static RC_INLINE uint32_t rc_shl(uint32_t a, uint32_t b)
{
    return b < 32u ? (uint32_t)(a << b) : 0u;
}

static RC_INLINE uint32_t rc_shr(uint32_t a, uint32_t b)
{
    return b < 32u ? a >> b : 0u;
}

static RC_INLINE uint32_t rc_sar(uint32_t a, uint32_t b)
{
    uint32_t k = b < 31u ? b : 31u;
#if defined(__GNUC__)
    return (uint32_t)((int32_t)a >> k);
#else
    uint32_t fill = (a & 0x80000000u) ? ~(0xffffffffu >> k) : 0u;
    return (a >> k) | fill;
#endif
}

static RC_INLINE uint32_t rc_rotl(uint32_t h, uint32_t k)
{
    k &= 31u;
    return (uint32_t)(h << k) | (h >> ((32u - k) & 31u));
}

static RC_INLINE uint32_t rc_rotr(uint32_t h, uint32_t k)
{
    k &= 31u;
    return (h >> k) | (uint32_t)(h << ((32u - k) & 31u));
}

static inline RC_UNUSED uint32_t rc_opaque(uint32_t w)
{
    return w;
}

#define RC_SIGN64 ((uint64_t)1 << 63)

static RC_INLINE uint64_t rc_w64(uint32_t lo, uint32_t hi)
{
    return (uint64_t)hi << 32 | lo;
}

#if defined(__BYTE_ORDER__) && defined(__ORDER_LITTLE_ENDIAN__) && __BYTE_ORDER__ == __ORDER_LITTLE_ENDIAN__
#define RC_LE64 1
#else
#define RC_LE64 0
#endif

static RC_INLINE uint64_t rc_get64(const uint32_t *p)
{
    uint64_t x;
    if (RC_LE64) {
        memcpy(&x, p, sizeof x);
        return x;
    }
    return rc_w64(p[0], p[1]);
}

static RC_INLINE void rc_put64(uint32_t *p, uint64_t x)
{
    if (RC_LE64) {
        memcpy(p, &x, sizeof x);
        return;
    }
    p[0] = (uint32_t)x;
    p[1] = (uint32_t)(x >> 32);
}

static RC_INLINE uint64_t rc_shl64(uint64_t x, uint32_t k, uint32_t k_hi)
{
    return k_hi == 0u && k < 64u ? x << k : 0u;
}

static RC_INLINE uint64_t rc_shr64(uint64_t x, uint32_t k, uint32_t k_hi)
{
    return k_hi == 0u && k < 64u ? x >> k : 0u;
}

static RC_INLINE uint64_t rc_sar64(uint64_t x, uint32_t k, uint32_t k_hi)
{
    uint32_t j = k_hi == 0u && k < 63u ? k : 63u;
#if defined(__GNUC__)
    return (uint64_t)((int64_t)x >> j);
#else
    uint64_t fill = (x & RC_SIGN64) ? ~(~(uint64_t)0 >> j) : 0u;
    return (x >> j) | fill;
#endif
}

static RC_INLINE uint64_t rc_rotl64(uint64_t x, uint32_t k)
{
    k &= 63u;
    return (x << k) | (x >> ((64u - k) & 63u));
}

static RC_INLINE uint64_t rc_rotr64(uint64_t x, uint32_t k)
{
    k &= 63u;
    return (x >> k) | (x << ((64u - k) & 63u));
}

static inline RC_UNUSED uint32_t rc_div(uint32_t a, uint32_t b)
{
    if (b == 0u) {
        rc_stop(RC_SASSERT);
    }
    return a / b;
}

static inline RC_UNUSED uint32_t rc_rem(uint32_t a, uint32_t b)
{
    if (b == 0u) {
        rc_stop(RC_SASSERT);
    }
    return a % b;
}

static inline RC_UNUSED int rc_sbad(uint32_t a, uint32_t b)
{
    return b == 0u || (a == 0x80000000u && b == 0xffffffffu);
}

static inline RC_UNUSED uint32_t rc_sdiv(uint32_t a, uint32_t b)
{
    if (rc_sbad(a, b)) {
        rc_stop(RC_SASSERT);
    }
    return (uint32_t)((int32_t)a / (int32_t)b);
}

static inline RC_UNUSED uint32_t rc_srem(uint32_t a, uint32_t b)
{
    if (rc_sbad(a, b)) {
        rc_stop(RC_SASSERT);
    }
    return (uint32_t)((int32_t)a % (int32_t)b);
}

static inline RC_UNUSED uint64_t rc_udiv64(uint64_t a, uint64_t b)
{
    if (b == 0u) {
        rc_stop(RC_SASSERT);
    }
    return a / b;
}

static inline RC_UNUSED uint64_t rc_urem64(uint64_t a, uint64_t b)
{
    if (b == 0u) {
        rc_stop(RC_SASSERT);
    }
    return a % b;
}

static inline RC_UNUSED int rc_sbad64(uint64_t a, uint64_t b)
{
    return b == 0u || (a == UINT64_C(0x8000000000000000) && b == UINT64_MAX);
}

static inline RC_UNUSED uint64_t rc_sdiv64(uint64_t a, uint64_t b)
{
    if (rc_sbad64(a, b)) {
        rc_stop(RC_SASSERT);
    }
    return (uint64_t)((int64_t)a / (int64_t)b);
}

static inline RC_UNUSED uint64_t rc_srem64(uint64_t a, uint64_t b)
{
    if (rc_sbad64(a, b)) {
        rc_stop(RC_SASSERT);
    }
    return (uint64_t)((int64_t)a % (int64_t)b);
}

static RC_INLINE uint64_t rc_umulhi64(uint64_t a, uint64_t b)
{
#if defined(__SIZEOF_INT128__)
    __extension__ typedef unsigned __int128 rc_u128;
    return (uint64_t)(((rc_u128)a * b) >> 64);
#else
    uint64_t lo = (a & 0xffffffffu) * (b & 0xffffffffu);
    uint64_t ab = (a >> 32) * (b & 0xffffffffu);
    uint64_t ba = (a & 0xffffffffu) * (b >> 32);
    uint64_t mid = (lo >> 32) + (ab & 0xffffffffu) + (ba & 0xffffffffu);
    return (a >> 32) * (b >> 32) + (ab >> 32) + (ba >> 32) + (mid >> 32);
#endif
}

static RC_INLINE uint64_t rc_smulhi64(uint64_t a, uint64_t b)
{
#if defined(__SIZEOF_INT128__)
    __extension__ typedef __int128 rc_i128;
    return (uint64_t)(((rc_i128)(int64_t)a * (int64_t)b) >> 64);
#else
    return rc_umulhi64(a, b) - ((a >> 63) ? b : 0u) - ((b >> 63) ? a : 0u);
#endif
}

static RC_INLINE uint64_t rc_umul128(uint64_t a, uint64_t b, uint64_t *hi)
{
#if defined(__SIZEOF_INT128__)
    __extension__ typedef unsigned __int128 rc_u128;
    rc_u128 p = (rc_u128)a * b;
    *hi = (uint64_t)(p >> 64);
    return (uint64_t)p;
#else
    *hi = rc_umulhi64(a, b);
    return a * b;
#endif
}

static RC_INLINE uint64_t rc_smul128(uint64_t a, uint64_t b, uint64_t *hi)
{
#if defined(__SIZEOF_INT128__)
    __extension__ typedef __int128 rc_i128;
    __extension__ typedef unsigned __int128 rc_u128;
    rc_i128 p = (rc_i128)(int64_t)a * (int64_t)b;
    *hi = (uint64_t)((rc_u128)p >> 64);
    return (uint64_t)p;
#else
    *hi = rc_smulhi64(a, b);
    return a * b;
#endif
}
