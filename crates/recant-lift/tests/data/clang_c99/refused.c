#include <stdint.h>
#include <stdarg.h>
float fmul(float a, float b) { return a * b; }
int to_int(double x) { return (int)(x * 2.0); }
int vsum(int n, ...) {
  va_list ap; va_start(ap, n); int s = 0;
  for (int i = 0; i < n; i++) s += va_arg(ap, int);
  va_end(ap); return s;
}
int deref(int *p) { return *p + 1; }
int32_t clamp_add(int32_t a, int32_t b) {
  int64_t s = (int64_t)a + b;
  return s > INT32_MAX ? INT32_MAX : s < INT32_MIN ? INT32_MIN : (int32_t)s;
}
uint32_t mix(uint32_t x) { return x * 0x9e3779b9u; }
