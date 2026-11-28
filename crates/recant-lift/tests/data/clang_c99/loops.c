#include <stdint.h>

uint32_t crc32_len16(uint32_t crc, const uint8_t buf[static restrict 16], uint32_t len) {
  uint32_t n = len < 16u ? len : 16u;
  for (uint32_t i = 0; i < n; i++) {
    crc ^= (uint32_t)buf[i];
    for (int j = 0; j < 8; j++) {
      crc = (crc >> 1) ^ (0xEDB88320u & (0u - (crc & 1u)));
    }
  }
  return crc;
}

uint32_t adler32_len16(uint32_t adler, const uint8_t buf[static restrict 16], uint32_t len) {
  uint32_t a = adler & 0xffffu, b = adler >> 16;
  for (uint32_t i = 0; i < len && i < 16u; i++) {
    a += buf[i];
    if (a >= 65521u) a -= 65521u;
    b += a;
    if (b >= 65521u) b -= 65521u;
  }
  return (b << 16) | a;
}

uint32_t fletcher16_len16(const uint8_t buf[static restrict 16], uint32_t len) {
  uint32_t n = len < 16u ? len : 16u;
  uint32_t s1 = 0, s2 = 0;
  for (uint32_t i = 0; i < n; i++) {
    s1 += buf[i];
    if (s1 >= 255u) s1 -= 255u;
    s2 += s1;
    if (s2 >= 255u) s2 -= 255u;
  }
  return (s2 << 8) | s1;
}

uint32_t fnv1a_len16(const uint8_t buf[static restrict 16], uint32_t len) {
  uint32_t h = 0x811C9DC5u;
  for (uint32_t i = 0; i < len && i < 16u; i++) {
    h ^= buf[i];
    h *= 0x01000193u;
  }
  return h;
}

int32_t fir_q15_n8(const int16_t x[static restrict 8], const int16_t h[static restrict 8], uint32_t taps) {
  uint32_t n = taps < 8u ? taps : 8u;
  int32_t acc = 0;
  for (uint32_t i = 0; i < n; i++) {
    acc += ((int32_t)x[i] * (int32_t)h[i]) >> 15;
  }
  return acc;
}

uint32_t dot_n8(const uint32_t a[static restrict 8], const uint32_t b[static restrict 8], uint32_t n) {
  uint32_t s = 0;
  for (uint32_t i = 0; i < n && i < 8u; i++) s += a[i] * b[i];
  return s;
}

uint32_t max_n8(const uint32_t a[static restrict 8], uint32_t n) {
  uint32_t m = n < 8u ? n : 8u;
  uint32_t best = 0;
  for (uint32_t i = 0; i < m; i++) best = a[i] > best ? a[i] : best;
  return best;
}
