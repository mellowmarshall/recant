#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

#define ROTL(x, k) (uint32_t)(((x) << (k)) | ((x) >> (32 - (k))))

static void round_(uint32_t *v0, uint32_t *v1, uint32_t *v2, uint32_t *v3)
{
    *v0 += *v1; *v1 = ROTL(*v1, 5); *v1 ^= *v0; *v0 = ROTL(*v0, 16);
    *v2 += *v3; *v3 = ROTL(*v3, 8); *v3 ^= *v2;
    *v0 += *v3; *v3 = ROTL(*v3, 7); *v3 ^= *v0;
    *v2 += *v1; *v1 = ROTL(*v1, 13); *v1 ^= *v2; *v2 = ROTL(*v2, 16);
}

int main(int argc, char **argv)
{
    uint32_t n = argc > 1 ? (uint32_t)strtoul(argv[1], NULL, 10) : 0;
    uint32_t v0 = 0x03020100u, v1 = 0x07060504u;
    uint32_t v2 = 0x6c796765u ^ 0x03020100u, v3 = 0x74656462u ^ 0x07060504u;
    uint32_t i;
    for (i = 0; i < n; i++) {
        uint32_t m = i * 0x9E3779B9u;
        v3 ^= m;
        round_(&v0, &v1, &v2, &v3);
        round_(&v0, &v1, &v2, &v3);
        v0 ^= m;
    }
    v2 ^= 0xFFu;
    round_(&v0, &v1, &v2, &v3); round_(&v0, &v1, &v2, &v3);
    round_(&v0, &v1, &v2, &v3); round_(&v0, &v1, &v2, &v3);
    printf("out [%lu, %lu, %lu, %lu]\n", (unsigned long)v0, (unsigned long)v1, (unsigned long)v2, (unsigned long)v3);
    return 0;
}
