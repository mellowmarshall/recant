#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#define N 256
static const int32_t QCOS[65] = {32767, 32757, 32728, 32678, 32609, 32521, 32412, 32285, 32137, 31971, 31785, 31580, 31356, 31113, 30852, 30571, 30273, 29956, 29621, 29268, 28898, 28510, 28105, 27683, 27245, 26790, 26319, 25832, 25329, 24811, 24279, 23731, 23170, 22594, 22005, 21403, 20787, 20159, 19519, 18868, 18204, 17530, 16846, 16151, 15446, 14732, 14010, 13279, 12539, 11793, 11039, 10278, 9512, 8739, 7962, 7179, 6393, 5602, 4808, 4011, 3212, 2410, 1608, 804, 0};
static int32_t twr[N / 2], twi[N / 2];
static int32_t sext16(uint32_t h)
{
    return (int32_t)((h >> 16) ^ 0x8000u) - 0x8000;
}
static int32_t round_sat(int32_t a, int32_t t)
{
    int32_t h = (a + ((t + 32768) >> 15)) >> 1;
    return h < -32768 ? -32768 : h > 32767 ? 32767 : h;
}
static uint32_t bitrev8(uint32_t i)
{
    uint32_t r = 0, b;
    for (b = 0; b < 8; b++)
        r |= ((i >> b) & 1u) << (7 - b);
    return r;
}
static void fft(int32_t *vr, int32_t *vi)
{
    uint32_t i, half, lo;
    for (i = 0; i < N; i++) {
        uint32_t j = bitrev8(i);
        if (i < j) {
            int32_t t = vr[i]; vr[i] = vr[j]; vr[j] = t;
            t = vi[i]; vi[i] = vi[j]; vi[j] = t;
        }
    }
    for (half = 1; half < N; half <<= 1) {
        for (lo = 0; lo < N; lo++) {
            if ((lo & half) == 0) {
                uint32_t k = (lo & (half - 1)) * (128 / half);
                int32_t br = vr[lo + half], bi = vi[lo + half];
                int32_t tr = br * twr[k] - bi * twi[k];
                int32_t ti = br * twi[k] + bi * twr[k];
                int32_t ar = vr[lo], ai = vi[lo];
                vr[lo] = round_sat(ar, tr);
                vi[lo] = round_sat(ai, ti);
                vr[lo + half] = round_sat(ar, -tr);
                vi[lo + half] = round_sat(ai, -ti);
            }
        }
    }
}
int main(int argc, char **argv)
{
    uint32_t n = argc > 1 ? (uint32_t)strtoul(argv[1], NULL, 10) : 0;
    uint32_t seed = 0, acc = 0, i, k;
    int32_t vr[N], vi[N];
    for (k = 0; k < N / 2; k++) {
        twr[k] = k <= 64 ? QCOS[k] : -QCOS[128 - k];
        twi[k] = k <= 64 ? -QCOS[64 - k] : -QCOS[k - 64];
    }
    for (i = 0; i < n; i++) {
        seed += 0x9E3779B9u;
        for (k = 0; k < N; k++) {
            vr[k] = sext16((seed ^ (k * 0x85EBCA6Bu)) * 0xC2B2AE35u);
            vi[k] = sext16((seed ^ (k * 0x27D4EB2Fu)) * 0x165667B1u);
        }
        fft(vr, vi);
        for (k = 0; k < N; k++) {
            acc = (acc << 5) | (acc >> 27);
            acc ^= (uint32_t)vr[k];
            acc += (uint32_t)vi[k];
        }
    }
    printf("out [%lu]\n", (unsigned long)acc);
    return 0;
}
