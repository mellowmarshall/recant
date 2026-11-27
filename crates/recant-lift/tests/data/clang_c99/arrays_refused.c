#include <stdint.h>

uint32_t plain_ptr(const uint32_t *p) { return p[0] + p[1]; }
uint32_t decayed_arr(const uint32_t a[4]) { return a[0] + a[1]; }
uint32_t restrict_no_static(const uint32_t *restrict p) { return p[0] + p[1]; }
uint32_t static_no_restrict(const uint32_t a[static 4]) { return a[0] + a[1]; }
uint32_t volatile_arr(const volatile uint32_t a[static restrict 4]) { return a[0] + a[1]; }
uint32_t atomic_arr(const uint32_t a[static restrict 4]) { return __atomic_load_n(&a[0], __ATOMIC_RELAXED); }
uint32_t oob_const(const uint32_t a[static restrict 4]) { return a[4]; }
uint32_t oob_loop(const uint32_t a[static restrict 4]) {
  uint32_t s = 0;
  for (int i = 0; i < 5; i++) s += a[i];
  return s;
}
uint32_t unbounded_idx(const uint32_t a[static restrict 4], uint32_t i) { return a[i]; }
uint32_t unbounded_loop(const uint32_t a[static restrict 4], uint32_t n) {
  uint32_t s = 0;
  for (uint32_t i = 0; i < n; i++) s += a[i];
  return s;
}
uint32_t *ret_ptr(uint32_t a[static restrict 4]) { return &a[1]; }
uint32_t valid_neighbor(const uint32_t a[static restrict 4]) { return a[0] ^ a[3]; }
