#include <stdint.h>

uint32_t dot4(const uint32_t a[static restrict 4], const uint32_t b[static restrict 4]) {
  uint32_t s = 0;
  for (int i = 0; i < 4; i++) s += a[i] * b[i];
  return s;
}

int32_t fir4_q15(const int16_t x[static restrict 4], const int16_t h[static restrict 4]) {
  int32_t acc = 0;
  for (int i = 0; i < 4; i++) {
    int32_t p = (int32_t)x[i] * (int32_t)h[i];
    acc += p >> 15;
  }
  return acc;
}

uint32_t crc32_buf4(uint32_t crc, const uint8_t buf[static restrict 4]) {
  for (int i = 0; i < 4; i++) {
    crc ^= (uint32_t)buf[i];
    for (int j = 0; j < 8; j++) {
      crc = (crc >> 1) ^ (0xEDB88320u & (0u - (crc & 1u)));
    }
  }
  return crc;
}

uint32_t sum8(const uint32_t a[static restrict 8]) {
  uint32_t s = 0;
  for (int i = 0; i < 8; i++) s += a[i];
  return s;
}

void chacha_qr_buf(uint32_t s[static restrict 4]) {
  uint32_t a = s[0], b = s[1], c = s[2], d = s[3];
  a += b; d ^= a; d = (d << 16) | (d >> 16);
  c += d; b ^= c; b = (b << 12) | (b >> 20);
  a += b; d ^= a; d = (d << 8) | (d >> 24);
  c += d; b ^= c; b = (b << 7) | (b >> 25);
  s[0] = a; s[1] = b; s[2] = c; s[3] = d;
}

void rev4(uint32_t a[static restrict 4]) {
  uint32_t t0 = a[0], t1 = a[1];
  a[0] = a[3]; a[3] = t0;
  a[1] = a[2]; a[2] = t1;
}

void xor_mask4(uint32_t dst[static restrict 4], const uint32_t key[static restrict 4]) {
  for (int i = 0; i < 4; i++) dst[i] ^= key[i];
}

uint32_t indexed_lut4(const uint32_t a[static restrict 4], uint32_t idx) {
  return a[idx & 3u];
}
