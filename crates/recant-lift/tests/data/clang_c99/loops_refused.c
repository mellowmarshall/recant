#include <stdint.h>

uint32_t unclamped_n(const uint32_t a[static restrict 8], uint32_t n) {
  uint32_t s = 0;
  for (uint32_t i = 0; i < n; i++) s += a[i];
  return s;
}

uint32_t clamp_over_cap(const uint32_t a[static restrict 8], uint32_t n) {
  uint32_t m = n < 12u ? n : 12u;
  uint32_t s = 0;
  for (uint32_t i = 0; i < m; i++) s += a[i];
  return s;
}

uint32_t narrow_counter(const uint8_t a[static restrict 300], uint32_t n) {
  uint32_t m = n < 300u ? n : 300u;
  uint32_t s = 0;
  for (uint8_t i = 0; i < m; i++) s += a[i];
  return s;
}

uint32_t start_counter(const uint32_t a[static restrict 8], uint32_t start, uint32_t n) {
  uint32_t m = n < 8u ? n : 8u;
  uint32_t s = 0;
  for (uint32_t i = start; i != m; i++) s += a[i & 7u];
  return s;
}

void store_prefix(uint32_t a[static restrict 8], uint32_t key, uint32_t n) {
  uint32_t m = n < 8u ? n : 8u;
  for (uint32_t i = 0; i < m; i++) a[i] ^= key;
}

uint32_t valid_neighbor(const uint32_t a[static restrict 8], uint32_t n) {
  uint32_t s = 0;
  for (uint32_t i = 0; i < n && i < 8u; i++) s += a[i];
  return s;
}
