#define _POSIX_C_SOURCE 200809L
#include <stdint.h>
#include <stdlib.h>
#include <time.h>

/* Compile separately so the optimizer cannot specialize the loop for
   either implementation or cancel repeated reversible operations. */
static uint64_t now_ns(void)
{
    struct timespec t;
    if (clock_gettime(CLOCK_MONOTONIC, &t) != 0) exit(4);
    return (uint64_t)t.tv_sec * 1000000000u + (uint64_t)t.tv_nsec;
}

uint64_t elapsed(void (*kernel)(uint32_t *), uint32_t *v, uint32_t count)
{
    uint64_t start = now_ns();
    for (uint32_t i = 0; i < count; ++i) kernel(v);
    uint64_t end = now_ns();
    if (end <= start) exit(5);
    return end - start;
}
