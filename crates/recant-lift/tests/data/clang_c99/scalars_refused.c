#include <stdint.h>
void divmod10_plain(uint32_t n, uint32_t *q, uint32_t *r) { *q = n / 10u; *r = n % 10u; }
void divmod10_static(uint32_t n, uint32_t q[static 1], uint32_t r[static 1]) { *q = n / 10u; *r = n % 10u; }
void divmod10_restrict(uint32_t n, uint32_t *restrict q, uint32_t *restrict r) { *q = n / 10u; *r = n % 10u; }
uint32_t xorshift32_valid(uint32_t state[static restrict 1]) {
  uint32_t x = *state; x ^= x << 13; x ^= x >> 17; x ^= x << 5; *state = x; return x;
}
