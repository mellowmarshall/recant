#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
__extension__ typedef __int128 i128;
__extension__ typedef unsigned __int128 u128;
enum { OVF = 1, DIV0 = 2, NPD = 3 };
static const int64_t ATAN[20] = {3373259426, 1991351318, 1052175346, 534100635, 268086748, 134174063, 67103403, 33553749, 16777131, 8388597, 4194303, 2097152, 1048576, 524288, 262144, 131072, 65536, 32768, 16384, 8192};
static const int64_t HALF_PI = 6746518852, INV_GAIN = 667681663044, PI = 205887;
static const int64_t P0[16] = {21517786152, 0, 4294967296, 0, 0, 21517786152, 0, 4294967296, 4294967296, 0, 4337916968, 0, 0, 4294967296, 0, 4337916968};
static const int64_t R0[4] = {1073741824, 0, 0, 4294967};
static const int32_t B0[2] = {0, 0};
static i128 round_shift(i128 v, int s)
{
    return s == 0 ? v : (v >> s) + ((v >> (s - 1)) & 1);
}
static int round_div(i128 n, i128 d, i128 *out)
{
    i128 q, r;
    if (d == 0)
        return DIV0;
    if (d < 0) {
        if (n == (i128)((u128)1 << 127))
            return OVF;
        n = -n;
        d = -d;
    }
    q = n / d;
    r = n % d;
    if (r < 0) {
        q -= 1;
        r += d;
    }
    *out = r >= d - r ? q + 1 : q;
    return 0;
}
static int fit(i128 v, int frac, int64_t *out)
{
    i128 lim = (i128)1 << (frac == 16 ? 31 : 63);
    if (v < -lim || v >= lim)
        return OVF;
    *out = (int64_t)v;
    return 0;
}
static int qmul(const int64_t *a, int fa, const int64_t *b, int fb, int64_t *o, int fo, int n, int m, int p)
{
    int i, j, k, e;
    for (i = 0; i < n; i++)
        for (j = 0; j < p; j++) {
            i128 s = 0;
            for (k = 0; k < m; k++)
                if (__builtin_add_overflow(s, (i128)a[i * m + k] * b[k * p + j], &s))
                    return OVF;
            if ((e = fit(round_shift(s, fa + fb - fo), fo, &o[i * p + j])))
                return e;
        }
    return 0;
}
static void transpose(const int64_t *a, int64_t *o, int n, int m)
{
    int i, j;
    for (i = 0; i < n; i++)
        for (j = 0; j < m; j++)
            o[j * n + i] = a[i * m + j];
}
static int zip(const int64_t *a, const int64_t *b, int64_t *o, int len, int sign)
{
    int i, e;
    for (i = 0; i < len; i++)
        if ((e = fit((i128)a[i] + sign * (i128)b[i], 32, &o[i])))
            return e;
    return 0;
}
static int dec(i128 *s, int64_t a, int64_t b)
{
    return __builtin_sub_overflow(*s, (i128)a * b, s) ? OVF : 0;
}
static u128 sqrt_round(u128 v)
{
    u128 rem = v, root = 0, bit = (u128)1 << 126;
    while (bit > rem)
        bit >>= 2;
    while (bit != 0) {
        if (rem >= root + bit) {
            rem -= root + bit;
            root = (root >> 1) + bit;
        } else
            root >>= 1;
        bit >>= 2;
    }
    return v - root * root > root ? root + 1 : root;
}
static int solve_spd(const int64_t *s, int64_t *x, int n, int cols)
{
    int64_t l[4] = {0, 0, 0, 0};
    int i, j, k, c, e;
    i128 q;
    for (j = 0; j < n; j++) {
        i128 d = (i128)s[j * n + j] << 32;
        for (k = 0; k < j; k++)
            if ((e = dec(&d, l[j * n + k], l[j * n + k])))
                return e;
        if (d <= 0)
            return NPD;
        if ((e = fit((i128)sqrt_round((u128)d), 32, &l[j * n + j])))
            return e;
        for (i = j + 1; i < n; i++) {
            i128 t = (i128)s[i * n + j] << 32;
            for (k = 0; k < j; k++)
                if ((e = dec(&t, l[i * n + k], l[j * n + k])))
                    return e;
            if ((e = round_div(t, l[j * n + j], &q)) || (e = fit(q, 32, &l[i * n + j])))
                return e;
        }
    }
    for (c = 0; c < cols; c++) {
        for (i = 0; i < n; i++) {
            i128 t = (i128)x[i * cols + c] << 32;
            for (k = 0; k < i; k++)
                if ((e = dec(&t, l[i * n + k], x[k * cols + c])))
                    return e;
            if ((e = round_div(t, l[i * n + i], &q)) || (e = fit(q, 32, &x[i * cols + c])))
                return e;
        }
        for (i = n - 1; i >= 0; i--) {
            i128 t = (i128)x[i * cols + c] << 32;
            for (k = i + 1; k < n; k++)
                if ((e = dec(&t, l[k * n + i], x[k * cols + c])))
                    return e;
            if ((e = round_div(t, l[i * n + i], &q)) || (e = fit(q, 32, &x[i * cols + c])))
                return e;
        }
    }
    return 0;
}
static int32_t wrap_angle(int32_t a)
{
    int64_t v = (int64_t)a + PI, m = 2 * PI, q = v / m;
    if (v % m < 0)
        q -= 1;
    return (int32_t)((int64_t)a - m * q);
}
static int sub32(int32_t a, int32_t b, int32_t *o)
{
    int64_t v = (int64_t)a - b;
    if (v < INT32_MIN || v > INT32_MAX)
        return OVF;
    *o = (int32_t)v;
    return 0;
}
static void polar(int32_t dx, int32_t dy, int64_t *mag, int32_t *ang)
{
    int64_t x = (int64_t)dx * 65536, y = (int64_t)dy * 65536, z = 0, t;
    int i;
    if (dx == 0 && dy == 0) {
        *mag = 0;
        *ang = 0;
        return;
    }
    if (x < 0) {
        if (y >= 0) {
            t = x; x = y; y = -t; z = HALF_PI;
        } else {
            t = x; x = -y; y = t; z = -HALF_PI;
        }
    }
    for (i = 0; i < 20; i++) {
        int64_t ddx = y >> i, ddy = x >> i;
        if (y >= 0) {
            x += ddx; y -= ddy; z += ATAN[i];
        } else {
            x -= ddx; y += ddy; z -= ATAN[i];
        }
    }
    *ang = wrap_angle((int32_t)round_shift(z, 16));
    *mag = (int64_t)round_shift((i128)x * INV_GAIN, 56);
}
static int update_rows(const int32_t *x, const int64_t *p, const int32_t *z, int64_t *h, int32_t *y, int64_t *r, int64_t *b, int64_t *s, int *m)
{
    int32_t dx, dy, rho, ang;
    int64_t mag, ht[8], bt[8], rr = 0, d, ha = 0, hb = 0;
    i128 q, r2;
    int e, theta = 0;
    if ((e = sub32(x[0], B0[0], &dx)) || (e = sub32(x[1], B0[1], &dy)))
        return e;
    polar(dx, dy, &mag, &ang);
    if (mag < INT32_MIN || mag > INT32_MAX)
        return OVF;
    rho = (int32_t)mag;
    if (rho == 0) {
        *m = 0;
        return 0;
    }
    memset(h, 0, 8 * sizeof *h);
    if ((e = round_div((i128)dx << 32, rho, &q)) || (e = fit(q, 32, &h[0])) || (e = round_div((i128)dy << 32, rho, &q))
        || (e = fit(q, 32, &h[1])))
        return e;
    if (rho >= 65536) {
        r2 = (i128)rho * rho;
        theta = !round_div(-((i128)dy << 48), r2, &q) && !fit(q, 32, &ha) && !round_div((i128)dx << 48, r2, &q)
            && !fit(q, 32, &hb);
    }
    if ((e = sub32(z[0], rho, &y[0])) || (e = sub32(z[1], ang, &y[1])))
        return e;
    y[1] = wrap_angle(y[1]);
    if (theta) {
        h[4] = ha;
        h[5] = hb;
        transpose(h, ht, 2, 4);
        if (!qmul(h, 32, p, 32, b, 32, 2, 4, 4) && !qmul(b, 32, ht, 32, bt, 32, 2, 4, 2) && !zip(bt, R0, s, 4, 1)) {
            memcpy(r, R0, 4 * sizeof *r);
            *m = 2;
            return 0;
        }
    }
    rr = R0[0];
    if ((e = qmul(h, 32, p, 32, b, 32, 1, 4, 4)) || (e = qmul(b, 32, h, 32, &d, 32, 1, 4, 1)) || (e = zip(&d, &rr, s, 1, 1)))
        return e;
    r[0] = rr;
    *m = 1;
    return 0;
}
static int update(const int32_t *x, const int64_t *p, const int32_t *z, int32_t *nx, int64_t *np, uint32_t *used)
{
    int64_t h[8], r[4], b[8], s[4], gain[8], dxv[4], yw[2], kh[16], a[16], at[16], ap[16], jo[16], kr[8], gt[8], krk[16];
    int64_t id[16] = {4294967296, 0, 0, 0, 0, 4294967296, 0, 0, 0, 0, 4294967296, 0, 0, 0, 0, 4294967296};
    int32_t y[2];
    int m, e, i;
    if ((e = update_rows(x, p, z, h, y, r, b, s, &m)))
        return e;
    if (m == 0) {
        memcpy(nx, x, 4 * sizeof *x);
        memcpy(np, p, 16 * sizeof *p);
        *used = 0;
        return 0;
    }
    if ((e = solve_spd(s, b, m, 4)))
        return e;
    transpose(b, gain, m, 4);
    yw[0] = y[0];
    yw[1] = y[1];
    if ((e = qmul(gain, 32, yw, 16, dxv, 16, 4, m, 1)))
        return e;
    for (i = 0; i < 4; i++)
        if ((int64_t)x[i] + dxv[i] < INT32_MIN || (int64_t)x[i] + dxv[i] > INT32_MAX)
            return OVF;
        else
            nx[i] = (int32_t)((int64_t)x[i] + dxv[i]);
    transpose(gain, gt, 4, m);
    if ((e = qmul(gain, 32, h, 32, kh, 32, 4, m, 4)) || (e = zip(id, kh, a, 16, -1)) || (e = qmul(a, 32, p, 32, ap, 32, 4, 4, 4)))
        return e;
    transpose(a, at, 4, 4);
    if ((e = qmul(ap, 32, at, 32, jo, 32, 4, 4, 4)) || (e = qmul(gain, 32, r, 32, kr, 32, 4, m, m))
        || (e = qmul(kr, 32, gt, 32, krk, 32, 4, m, 4)) || (e = zip(jo, krk, np, 16, 1)))
        return e;
    *used = 1 + (m == 2);
    return 0;
}
int main(int argc, char **argv)
{
    uint32_t n = argc > 1 ? (uint32_t)strtoul(argv[1], NULL, 10) : 0;
    uint32_t seed = 0, acc = 0, i, k, st[2];
    int32_t x[4], z[2], x2[4];
    int64_t p2[16];
    for (i = 0; i < n; i++) {
        seed += 0x9E3779B9u;
        x[0] = 1179648 + ((int32_t)((seed ^ 0x85EBCA6Bu) * 0xC2B2AE35u) >> 12);
        x[1] = 786432 + ((int32_t)((seed ^ 0x27D4EB2Fu) * 0x165667B1u) >> 12);
        x[2] = (int32_t)((seed ^ 0x9E3779B1u) * 0x85EBCA77u) >> 15;
        x[3] = (int32_t)((seed ^ 0xC2B2AE3Du) * 0x27D4EB2Fu) >> 15;
        z[0] = 1417800 + ((int32_t)((seed ^ 0x165667B1u) * 0x9E3779B1u) >> 14);
        z[1] = 38535 + ((int32_t)((seed ^ 0x85EBCA77u) * 0xC2B2AE3Du) >> 18);
        st[1] = 0;
        st[0] = (uint32_t)update(x, P0, z, x2, p2, &st[1]);
        if (st[0]) {
            memcpy(x2, x, sizeof x2);
            memcpy(p2, P0, sizeof p2);
            st[1] = 0;
        }
        for (k = 0; k < 4; k++) {
            acc = (acc << 5) | (acc >> 27);
            acc ^= (uint32_t)x2[k];
        }
        for (k = 0; k < 16; k++) {
            acc = (acc << 5) | (acc >> 27);
            acc ^= (uint32_t)p2[k];
            acc += (uint32_t)((uint64_t)p2[k] >> 32);
        }
        for (k = 0; k < 2; k++) {
            acc = (acc << 5) | (acc >> 27);
            acc += st[k];
        }
    }
    printf("out [%lu]\n", (unsigned long)acc);
    return 0;
}
