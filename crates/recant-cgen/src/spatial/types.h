/* Standalone Law L13 network. Compile as ISO C99. */
#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef enum { SEND, RECV, UNSEND, UNRECV, COMMIT, ADD, XOR, SWAP, ROTL } Kind;
typedef struct {
    Kind kind;
    size_t reg, operand; /* second register or dense channel index */
    uint32_t imm;
} Op;

typedef struct {
    uint32_t id;
    const char *const *name;
    const char *arch;
    uint64_t period, delay;
    size_t words, count, pc;
    const Op *code, *trace;
    uint32_t *regs, *initial;
    int seeded;
} Region;

typedef struct {
    uint32_t id, src, dst;
    const char *const *name;
    size_t cap, head, tail, len, initial_len;
    unsigned word_bits;
    uint32_t *buf, *log;
    size_t transfers, limit;
} Channel;

typedef struct { uint32_t channel_id, word; } Receipt;
static size_t committed;
