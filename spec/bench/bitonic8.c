#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#define CS(a, b) do { int32_t x_ = (int32_t)(a), y_ = (int32_t)(b); \
    (a) = (uint32_t)(x_ < y_ ? x_ : y_); (b) = (uint32_t)(x_ < y_ ? y_ : x_); } while (0)
int main(int argc, char **argv)
{
    uint32_t n = argc > 1 ? (uint32_t)strtoul(argv[1], NULL, 10) : 0;
    uint32_t seed = 0, acc = 0, i, v0, v1, v2, v3, v4, v5, v6, v7;
    for (i = 0; i < n; i++) {
        seed += 0x9E3779B9u;
        v0 = (seed ^ (0u * 0x85EBCA6Bu)) * 0xC2B2AE35u;
        v1 = (seed ^ (1u * 0x85EBCA6Bu)) * 0xC2B2AE35u;
        v2 = (seed ^ (2u * 0x85EBCA6Bu)) * 0xC2B2AE35u;
        v3 = (seed ^ (3u * 0x85EBCA6Bu)) * 0xC2B2AE35u;
        v4 = (seed ^ (4u * 0x85EBCA6Bu)) * 0xC2B2AE35u;
        v5 = (seed ^ (5u * 0x85EBCA6Bu)) * 0xC2B2AE35u;
        v6 = (seed ^ (6u * 0x85EBCA6Bu)) * 0xC2B2AE35u;
        v7 = (seed ^ (7u * 0x85EBCA6Bu)) * 0xC2B2AE35u;
        CS(v0, v1);
        CS(v3, v2);
        CS(v4, v5);
        CS(v7, v6);
        CS(v0, v2);
        CS(v1, v3);
        CS(v6, v4);
        CS(v7, v5);
        CS(v0, v1);
        CS(v2, v3);
        CS(v5, v4);
        CS(v7, v6);
        CS(v0, v4);
        CS(v1, v5);
        CS(v2, v6);
        CS(v3, v7);
        CS(v0, v2);
        CS(v1, v3);
        CS(v4, v6);
        CS(v5, v7);
        CS(v0, v1);
        CS(v2, v3);
        CS(v4, v5);
        CS(v6, v7);
        acc ^= v0;
        acc += v1 * 3u;
        acc ^= v2;
        acc += v3 * 5u;
        acc ^= v4;
        acc += v5 * 7u;
        acc ^= v6;
        acc += v7 * 9u;
        acc = (acc << 5) | (acc >> 27);
    }
    printf("out [%lu]\n", (unsigned long)acc);
    return 0;
}
