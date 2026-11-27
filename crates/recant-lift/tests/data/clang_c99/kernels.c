#include <stdint.h>

uint32_t chacha_qr_d(uint32_t a, uint32_t b, uint32_t c, uint32_t d) {
  a += b; d ^= a; d = (d << 16) | (d >> 16);
  c += d; b ^= c; b = (b << 12) | (b >> 20);
  a += b; d ^= a; d = (d << 8) | (d >> 24);
  c += d; b ^= c; b = (b << 7) | (b >> 25);
  return d ^ b;
}

uint32_t crc32_byte(uint32_t crc, uint32_t byte) {
  crc ^= byte & 0xffu;
  for (int i = 0; i < 8; i++)
    crc = (crc >> 1) ^ (0xEDB88320u & (0u - (crc & 1u)));
  return crc;
}

uint32_t murmur3_fmix(uint32_t h) {
  h ^= h >> 16; h *= 0x85ebca6bu;
  h ^= h >> 13; h *= 0xc2b2ae35u;
  h ^= h >> 16;
  return h;
}

uint32_t pcg_hash(uint32_t input) {
  uint32_t state = input * 747796405u + 2891336453u;
  uint32_t word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
  return (word >> 22u) ^ word;
}

uint32_t xorshift32(uint32_t x) {
  x ^= x << 13; x ^= x >> 17; x ^= x << 5;
  return x;
}

int32_t q15_mul_sat(int32_t a, int32_t b) {
  int32_t p = (int32_t)(int16_t)a * (int32_t)(int16_t)b;
  p >>= 15;
  if (p > 32767) p = 32767;
  if (p < -32768) p = -32768;
  return p;
}

uint8_t sat_add_u8(uint8_t a, uint8_t b) {
  unsigned s = (unsigned)a + b;
  return s > 255u ? 255u : (uint8_t)s;
}

int16_t abs_diff_i16(int16_t a, int16_t b) {
  int d = a - b;
  return (int16_t)(d < 0 ? -d : d);
}

uint32_t isqrt(uint32_t n) {
  uint32_t r = 0, bit = 1u << 30;
  while (bit > n) bit >>= 2;
  while (bit) {
    if (n >= r + bit) { n -= r + bit; r = (r >> 1) + bit; } else r >>= 1;
    bit >>= 2;
  }
  return r;
}

uint32_t popcnt(uint32_t x) {
  uint32_t c = 0;
  for (int i = 0; i < 32; i++) c += (x >> i) & 1u;
  return c;
}

uint32_t collatz_step(uint32_t x) { return (x & 1u) ? 3u * x + 1u : x / 2u; }

uint32_t gcd(uint32_t a, uint32_t b) {
  while (b) { uint32_t t = a % b; a = b; b = t; }
  return a;
}
