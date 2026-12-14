#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

static uint64_t rotl64(uint64_t x, unsigned k)
{
    k &= 63u;
    return k == 0u ? x : (x << k) | (x >> (64u - k));
}

int main(int argc, char **argv)
{
    uint32_t n = argc > 1 ? (uint32_t)strtoul(argv[1], NULL, 10) : 0;
    uint64_t a = 0x9E3779B97F4A7C15u, b = 0xD1B54A32D192ED03u, c = 0, acc = 0;
    int64_t s = 0;
    uint32_t i;
    for (i = 0; i < n; i++) {
        a += b;
        b -= a >> 7;
        c ^= a * b;
        b = rotl64(b, 13u);
        a ^= c << 9;
        c ^= b >> (i & 63u);
        a ^= b << ((i * 7u) & 63u);
        b = rotl64(b, 64u - (i & 63u));
        s = (int64_t)((uint64_t)s + (uint64_t)((int64_t)c >> (i & 31u)));
        if (a < b) {
            acc += c;
        } else {
            acc ^= c;
        }
        if (s < (int64_t)b) {
            acc = rotl64(acc, 1u);
        }
        c ^= a * b;
        c ^= b >> (i & 63u);
    }
    printf("out [%lu, %lu]\n", (unsigned long)(uint32_t)acc, (unsigned long)(uint32_t)(acc >> 32));
    return 0;
}
