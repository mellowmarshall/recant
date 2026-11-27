#include <stdint.h>

static uint32_t MUT_TBL[4] = {1u, 2u, 3u, 4u};
const uint8_t EXT_TBL[4] = {0x63u, 0x7cu, 0x77u, 0x7bu};
static const float FLT_TBL[4] = {1.0f, 2.0f, 3.0f, 4.0f};
static const uint32_t SMALL_TBL[4] = {0x11111111u, 0x22222222u, 0x33333333u, 0x44444444u};
static const uint32_t *const PTR_TBL[2] = {&SMALL_TBL[0], &SMALL_TBL[1]};

extern void ext_sink(uint32_t *p);

uint32_t mut_global_write(uint32_t i, uint32_t v) {
  MUT_TBL[i & 3u] = v;
  return MUT_TBL[0];
}

uint32_t mut_global_read(uint32_t i) {
  return MUT_TBL[i & 3u];
}

uint8_t ext_const_read(uint32_t i) {
  return EXT_TBL[i & 3u];
}

float float_const_read(uint32_t i) {
  return FLT_TBL[i & 3u];
}

const uint32_t *ptr_const_read(uint32_t i) {
  return PTR_TBL[i & 1u];
}

uint32_t unbounded_table_idx(uint32_t i) {
  return SMALL_TBL[i];
}

uint32_t oob_mask_table_idx(uint32_t i) {
  return SMALL_TBL[i & 4u];
}

uint32_t uninit_local_read(uint32_t x) {
  uint32_t tmp[4];
  tmp[0] = x;
  uint32_t acc = 0;
  for (int i = 0; i < 4; i++) acc += tmp[i];
  return acc;
}

void escape_local_call(uint32_t x) {
  uint32_t tmp[4];
  tmp[0] = x;
  ext_sink(tmp);
}

void escape_local_store(uint32_t *out[static restrict 1], uint32_t x) {
  uint32_t tmp[4];
  tmp[0] = x;
  out[0] = tmp;
}

uint32_t vla_local(uint32_t n, uint32_t x) {
  uint32_t tmp[n];
  for (uint32_t i = 0; i < n; i++) tmp[i] = x + i;
  return tmp[0] ^ tmp[n - 1];
}

uint32_t local_dyn_idx(uint32_t x, uint32_t idx) {
  uint32_t tmp[4] = {0};
  tmp[0] = x;
  tmp[1] = x ^ 0x55555555u;
  return tmp[idx & 3u];
}

uint32_t valid_table_neighbor(uint32_t i) {
  return SMALL_TBL[i & 3u];
}
