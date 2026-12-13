#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

int main(int argc, char **argv)
{
    uint32_t n = argc > 1 ? (uint32_t)strtoul(argv[1], NULL, 10) : 0;
    uint32_t reg = 0xFFFFFFFFu;
    uint32_t i;
    int k;
    for (i = 0; i < n; i++) {
        reg ^= (i * 31u + 7u) & 255u;
        for (k = 0; k < 8; k++) {
            reg = (reg >> 1) ^ (0xEDB88320u & (0u - (reg & 1u)));
        }
    }
    printf("out [%lu]\n", (unsigned long)(reg ^ 0xFFFFFFFFu));
    return 0;
}
