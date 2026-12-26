#include <inttypes.h>

typedef void (*kernel_fn)(uint32_t *);
uint64_t elapsed(kernel_fn, uint32_t *, uint32_t);

typedef struct {
    uint32_t v[RC_NVARS + 1];
    uint32_t m[RC_MSIZE + 1];
} store;

static store input(uint32_t seed)
{
    store s = {0};
    uint32_t *words = RC_MEMORY ? s.m : s.v;
    size_t count = RC_MEMORY ? RC_MSIZE : RC_NVARS;
    for (size_t i = 0; i < count; ++i) {
        seed = seed * 1664525u + 1013904223u;
        words[i] = seed;
    }
    return s;
}

static int same(const store *x, const store *y)
{
    return !memcmp(x->v, y->v, sizeof x->v) && !memcmp(x->m, y->m, sizeof x->m);
}

static void check(int ok, const char *why, uint32_t seed)
{
    if (!ok) {
        fprintf(stderr, "%s at seed %" PRIu32 "\n", why, seed);
        exit(2);
    }
}

static void parity(void)
{
    for (uint32_t seed = 1; seed <= CASES; ++seed) {
        store initial = input(seed), actual = initial, expected = initial;
        rc_m = actual.m;
        rc_main_f(actual.v);
        rc_m = expected.m;
        ref_f(expected.v);
        check(same(&actual, &expected), "forward mismatch", seed);
        check(!same(&actual, &initial), "unchanged input", seed);
        rc_m = actual.m;
        rc_main_b(actual.v);
        check(same(&actual, &initial), "Recant inverse mismatch", seed);
        rc_m = expected.m;
        ref_b(expected.v);
        check(same(&expected, &initial), "reference inverse mismatch", seed);
        rc_m = NULL;
    }
}

static volatile uint32_t sink;

static uint64_t sample(kernel_fn kernel, store s)
{
    rc_m = s.m;
    for (uint32_t i = 0; i < WARMUP; ++i) kernel(s.v);
    uint64_t duration = elapsed(kernel, s.v, ITERATIONS);
    sink ^= s.v[0] ^ s.m[0];
    rc_m = NULL;
    return duration;
}

int main(void)
{
    rc_msize = (uint32_t)RC_MSIZE;
    parity();
    kernel_fn kernels[] = {rc_main_f, ref_f, rc_main_b, ref_b};
    for (unsigned round = 0; round < SAMPLES; ++round) {
        store initial = input(round + 1), transformed = initial;
        rc_m = transformed.m;
        ref_f(transformed.v);
        rc_m = NULL;
        uint64_t times[4];
        for (unsigned j = 0; j < 4; ++j) {
            unsigned k = (round + j) % 4;
            times[k] = sample(kernels[k], k < 2 ? initial : transformed);
        }
        for (unsigned j = 0; j < 4; ++j) printf("%" PRIu64 "\n", times[j]);
    }
    return 0;
}
