#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#define ROTL(v, n) (uint32_t)(((v) << (n)) | ((v) >> (32 - (n))))
#define QR(a, b, c, d) a += b; d ^= a; d = ROTL(d, 16); c += d; b ^= c; b = ROTL(b, 12); a += b; d ^= a; d = ROTL(d, 8); c += d; b ^= c; b = ROTL(b, 7);
static void block(const uint32_t in[16], uint32_t out[16]) {
    uint32_t x[16]; int i;
    for (i = 0; i < 16; i++) x[i] = in[i];
    for (i = 0; i < 10; i++) {
        QR(x[0], x[4], x[8], x[12]) QR(x[1], x[5], x[9], x[13]) QR(x[2], x[6], x[10], x[14]) QR(x[3], x[7], x[11], x[15])
        QR(x[0], x[5], x[10], x[15]) QR(x[1], x[6], x[11], x[12]) QR(x[2], x[7], x[8], x[13]) QR(x[3], x[4], x[9], x[14])
    }
    for (i = 0; i < 16; i++) out[i] = x[i] + in[i];
}
int main(int argc, char **argv) {
    uint32_t n = argc > 1 ? (uint32_t)strtoul(argv[1], 0, 10) : 0, acc[16] = {0}, st[16] = {0x61707865, 0x3320646e, 0x79622d32, 0x6b206574}, out[16];
    uint32_t i; int k;
    for (i = 0; i < n; i++) { st[12] = i; block(st, out); for (k = 0; k < 16; k++) acc[k] ^= out[k]; }
    for (k = 0; k < 16; k++) printf("%s%lu", k ? ", " : "out [", (unsigned long)acc[k]);
    printf("]\n");
    return 0;
}
