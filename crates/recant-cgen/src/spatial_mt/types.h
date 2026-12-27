/* Standalone Law L13 actors. Compile with -std=c11 -pthread. */
#include <inttypes.h>
#include <pthread.h>
#include <sched.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef enum { SEND, RECV, UNSEND, UNRECV, COMMIT, ADD, XOR, SWAP, ROTL } Kind;
typedef struct {
    Kind kind;
    size_t reg, operand;
    uint32_t imm;
} Op;

typedef struct {
    uint32_t id;
    const char *const *name;
    const char *arch;
    uint64_t period;
    size_t words, count;
    const Op *code, *trace;
    atomic_size_t parked_pc;
    uint32_t *regs, *initial;
    int seeded;
    pthread_t thread;
    struct Context *ctx;
    atomic_int done;
    uint64_t spins, launches[2];
} Region;

typedef struct {
    uint32_t id, src, dst;
    const char *const *name;
    size_t cap, initial_len;
    unsigned word_bits;
    uint32_t *buf, *initial, *log, *commits;
    size_t transfers, limit, committed, receipt_limit;
    atomic_size_t produced, consumed;
} Channel;

typedef struct Context {
    Region *actors;
    Channel *rings;
    atomic_int abort_flag, started;
    atomic_size_t inactive, wakeups;
    int inverse;
    uint64_t spins[2];
} Context;
