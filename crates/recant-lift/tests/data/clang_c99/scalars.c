#include <stdint.h>
void divmod10_c(uint32_t n, uint32_t q[static restrict 1], uint32_t r[static restrict 1]) { *q = n / 10u; *r = n % 10u; }
uint32_t add_carry_c(uint32_t a, uint32_t b, uint32_t cin, uint32_t cout[static restrict 1]) {
  uint32_t s = a + b, c1 = s < a; uint32_t t = s + (cin & 1u); *cout = c1 | (t < s); return t;
}
uint32_t xorshift32_c(uint32_t state[static restrict 1]) {
  uint32_t x = *state; x ^= x << 13; x ^= x >> 17; x ^= x << 5; *state = x; return x;
}
void mac_q15_c(int32_t acc[static restrict 1], int16_t a, int16_t b) { *acc += (int32_t)a * (int32_t)b; }
void ema_q15_c(int16_t acc[static restrict 1], int16_t x) { *acc = (int16_t)(*acc + ((x - *acc) >> 3)); }
