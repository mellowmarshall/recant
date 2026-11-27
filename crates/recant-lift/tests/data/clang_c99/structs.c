#include <stdint.h>
typedef struct { int32_t kp, ki, kd, integral, prev_err, out_min, out_max; } pid_state_t;
static int32_t clamp_i32(int32_t x, int32_t lo, int32_t hi) { if (x < lo) return lo; if (x > hi) return hi; return x; }
int32_t pid_step_q15(pid_state_t st[static restrict 1], int32_t setpoint, int32_t meas) {
  int32_t err = setpoint - meas, deriv = err - st->prev_err;
  int32_t integ = clamp_i32(st->integral + err, st->out_min, st->out_max);
  st->integral = integ; st->prev_err = err;
  int32_t p = (st->kp * err) >> 15, i = (st->ki * integ) >> 15, d = (st->kd * deriv) >> 15;
  return clamp_i32(p + i + d, st->out_min, st->out_max);
}
typedef struct { uint32_t s[4]; } qr_state_t;
static uint32_t rotl32(uint32_t v, unsigned n) { return (v << n) | (v >> (32u - n)); }
void chacha_qr_struct(qr_state_t st[static restrict 1]) {
  uint32_t a = st->s[0], b = st->s[1], c = st->s[2], d = st->s[3];
  a += b; d = rotl32(d ^ a, 16); c += d; b = rotl32(b ^ c, 12);
  a += b; d = rotl32(d ^ a, 8);  c += d; b = rotl32(b ^ c, 7);
  st->s[0] = a; st->s[1] = b; st->s[2] = c; st->s[3] = d;
}
typedef struct { uint32_t crc, count; } crc_ctx_t;
static uint32_t crc32_step(uint32_t crc, uint8_t byte) {
  crc ^= (uint32_t)byte;
  for (int j = 0; j < 8; j++) crc = (crc >> 1) ^ (0xEDB88320u & (0u - (crc & 1u)));
  return crc;
}
uint32_t crc32_ctx_buf4(crc_ctx_t ctx[static restrict 1], const uint8_t buf[static restrict 4]) {
  uint32_t c = ctx->crc;
  for (int i = 0; i < 4; i++) c = crc32_step(c, buf[i]);
  ctx->crc = c; ctx->count += 4u;
  return c;
}
typedef struct { int16_t h[4]; int32_t bias; uint32_t shift; } fir4_cfg_t;
int32_t fir4_ctx_q15(const fir4_cfg_t cfg[static restrict 1], const int16_t x[static restrict 4]) {
  int32_t acc = cfg->bias; uint32_t sh = cfg->shift & 15u;
  for (int i = 0; i < 4; i++) { int32_t p = (int32_t)x[i] * (int32_t)cfg->h[i]; acc += p >> sh; }
  return acc;
}
typedef struct { int32_t x; uint32_t y; int16_t tag; uint16_t flags; } vec2_t;
void vec2_mix(vec2_t v[static restrict 1], uint32_t k0, uint32_t k1) {
  uint32_t ux = (uint32_t)v->x ^ k0, uy = v->y + k1;
  v->x = (int32_t)(ux + rotl32(uy, 5)); v->y = uy ^ rotl32(ux, 11);
  v->tag = (int16_t)((uint16_t)v->tag + (uint16_t)(k0 & 0xffu));
  v->flags = (uint16_t)(v->flags ^ (uint16_t)(k1 & 0xffffu));
}
typedef struct { uint32_t a, b; } pair_t;
typedef struct { pair_t p; uint32_t tag; } inner_t;
typedef struct { inner_t lanes[4]; uint32_t salt; } outer_t;
void nested_pair_xor(outer_t o[static restrict 1]) {
  uint32_t s = o->salt, acc = 0;
  for (int i = 0; i < 4; i++) {
    uint32_t v = o->lanes[i].p.a ^ (o->lanes[i].p.b + s);
    o->lanes[i].p.a = v; o->lanes[i].tag ^= rotl32(v, 5); acc ^= o->lanes[i].tag;
  }
  o->salt = rotl32(s, 7) ^ acc;
}
