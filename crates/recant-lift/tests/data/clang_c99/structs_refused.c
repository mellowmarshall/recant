#include <stdint.h>
typedef struct { uint32_t a, b; } plain_s_t;
typedef struct { float x; uint32_t y; } float_s_t;
typedef struct { uint32_t *p; uint32_t y; } ptr_s_t;
typedef struct __attribute__((packed)) { uint8_t tag; uint32_t val; } packed_s_t;
typedef struct { packed_s_t items[2]; } packed_arr_s_t;
typedef struct { uint32_t arr[4]; uint32_t tail; } arr_tail_s_t;
typedef struct { volatile uint32_t v; uint32_t y; } vol_s_t;
extern uint32_t ext_helper(uint32_t x);
uint32_t no_restrict_struct(const plain_s_t s[static 1]) { return s->a + s->b; }
uint32_t restrict_no_static_struct(const plain_s_t *restrict s) { return s->a + s->b; }
uint32_t float_field_struct(const float_s_t s[static restrict 1]) { return (uint32_t)s->x + s->y; }
uint32_t ptr_field_struct(const ptr_s_t s[static restrict 1]) { return *s->p + s->y; }
uint32_t packed_struct(const packed_arr_s_t s[static restrict 1]) {
  uint32_t acc = 0; for (int i = 0; i < 2; i++) acc += (uint32_t)s->items[i].tag + s->items[i].val; return acc;
}
uint32_t oob_struct_array(const arr_tail_s_t s[static restrict 1]) {
  uint32_t acc = 0; for (int i = 0; i < 5; i++) acc += s->arr[i]; return acc;
}
uint32_t volatile_struct_field(const vol_s_t s[static restrict 1]) { return s->v + s->y; }
uint32_t atomic_struct_field(const plain_s_t s[static restrict 1]) { return __atomic_load_n(&s->a, __ATOMIC_RELAXED) + s->b; }
uint32_t extern_call_in_struct_fn(const plain_s_t s[static restrict 1]) { return ext_helper(s->a) + s->b; }
uint32_t valid_struct_neighbor(const plain_s_t s[static restrict 1]) { return s->a ^ s->b; }
