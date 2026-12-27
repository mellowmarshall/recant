
typedef enum { ROUND, PRODUCER, CONSUMER, CLOCK, REVERSE, HIGHEST } Policy;

static void fail(const char *reason) {
    fprintf(stderr, "spatial: %s\n", reason);
    exit(EXIT_FAILURE);
}

static uint32_t *storage(size_t count) {
    if (count > SIZE_MAX / sizeof(uint32_t)) fail("storage size overflow");
    uint32_t *data = calloc(count ? count : 1, sizeof(uint32_t));
    if (!data) fail("storage allocation failed");
    return data;
}

static size_t prev_slot(size_t pos, size_t cap) {
    return pos ? pos - 1 : cap - 1;
}

static size_t next_slot(size_t pos, size_t cap) {
    return (pos + 1) % cap;
}

static void push(Channel *ch, uint32_t *src, int front) {
    if (ch->len == ch->cap) fail("full channel");
    if (ch->word_bits < 32 && (*src >> ch->word_bits)) fail("word_bits overflow");
    size_t slot = front ? prev_slot(ch->head, ch->cap) : ch->tail;
    if (ch->buf[slot]) fail("non-zero FIFO slot");
    ch->buf[slot] = *src;
    *src = 0;
    if (front) ch->head = slot;
    else ch->tail = next_slot(slot, ch->cap);
    ++ch->len;
}

static void pop(Channel *ch, uint32_t *dst, int back) {
    if (dst && *dst) fail("non-zero destination");
    if (!ch->len) fail("empty channel");
    if (ch->transfers >= ch->limit) fail("transfer log overflow");
    size_t slot = back ? prev_slot(ch->tail, ch->cap) : ch->head;
    uint32_t word = ch->buf[slot];
    if (dst) *dst = word;
    else {
        if (committed >= commit_limit) fail("commit log overflow");
        receipts[committed++] = (Receipt){ch->id, word};
    }
    ch->log[ch->transfers++] = word;
    ch->buf[slot] = 0;
    if (back) ch->tail = slot;
    else ch->head = next_slot(slot, ch->cap);
    --ch->len;
}

static void execute(Region *r) {
    const Op *op = &r->trace[r->pc++];
    uint32_t *reg = &r->regs[op->reg];
    size_t b = op->operand;
    switch (op->kind) {
    case SEND: case UNRECV:
        push(&channels[b], reg, op->kind == UNRECV);
        break;
    case RECV: case UNSEND:
        pop(&channels[b], reg, op->kind == UNSEND);
        break;
    case COMMIT:
        pop(&channels[b], NULL, 0);
        break;
    case ADD:
        *reg = (uint32_t)((uint64_t)*reg + op->imm);
        break;
    case XOR:
        *reg ^= r->regs[b];
        break;
    case SWAP: {
        uint32_t tmp = *reg;
        *reg = r->regs[b];
        r->regs[b] = tmp;
        break;
    }
    case ROTL: {
        unsigned n = op->imm % 32;
        if (n) *reg = (uint32_t)(((uint64_t)*reg << n) | (*reg >> (32 - n)));
        break;
    }
    }
}

static int pushes(Kind k) {
    return k == SEND || k == UNRECV;
}

static int local(Kind k) {
    return k == ADD || k == ROTL || k == XOR || k == SWAP;
}

/* In an SPSC trace only the next instruction can be ready. Its remaining
   dependency is exactly one FIFO token or one free slot. */
static int ready(const Region *r) {
    if (r->pc == r->count) return 0;
    const Op *op = &r->trace[r->pc];
    if (local(op->kind)) return 1;
    const Channel *ch = &channels[op->operand];
    return pushes(op->kind) ? ch->len < ch->cap : ch->len > 0;
}

static uint64_t priority(const Region *r, Policy policy) {
    const Op *op = &r->trace[r->pc];
    switch (policy) {
    case CLOCK: return r->delay;
    case PRODUCER: case CONSUMER:
        if (local(op->kind)) return 1;
        return pushes(op->kind) == (policy == PRODUCER) ? 0 : 2;
    case HIGHEST:
        if (local(op->kind)) return UINT64_MAX;
        return UINT32_MAX - channels[op->operand].id;
    default: return 0;
    }
}

/* Keep time relative to the current edge, even when absolute time exceeds
   uint64_t. Ready ties retain their edge. Newly enabled steps must wait for
   a strictly later edge, so update the blocked clocks before issuing. */
static void advance_clocks(const Region *chosen) {
    uint64_t delta = chosen->delay;
    for (size_t i = 0; i < region_count; ++i) {
        Region *r = &regions[i];
        if (r->delay > delta || (r != chosen && ready(r))) r->delay -= delta;
        else r->delay = r->period - (delta - r->delay) % r->period;
    }
}

static void run(Policy policy, int backward) {
    for (size_t i = 0; i < region_count; ++i) {
        Region *r = &regions[i];
        r->trace = r->code + (backward ? r->count : 0);
        r->pc = 0;
        r->delay = r->period;
    }
    committed = 0;
    for (size_t i = 0; i < channel_count; ++i) channels[i].transfers = 0;

    size_t cursor = region_count && policy == REVERSE ? region_count - 1 : 0;
    for (size_t step = 0; step < step_count; ++step) {
        size_t best = region_count, i = cursor;
        uint64_t score = 0;
        for (size_t n = 0; n < region_count; ++n) {
            if (ready(&regions[i])) {
                uint64_t key = priority(&regions[i], policy);
                if (best == region_count || key < score) {
                    best = i;
                    score = key;
                }
                if (policy == ROUND || policy == REVERSE) break;
            }
            i = policy == REVERSE ? prev_slot(i, region_count) : next_slot(i, region_count);
        }
        if (best == region_count) fail("deadlock: no ready region");
        if (policy == CLOCK) advance_clocks(&regions[best]);
        if (policy == ROUND) cursor = next_slot(best, region_count);
        if (policy == REVERSE) cursor = prev_slot(best, region_count);
        schedule[step] = regions[best].id;
        execute(&regions[best]);
    }
    if (committed != commit_limit) fail("commit count mismatch");
    for (size_t i = 0; i < channel_count; ++i) {
        Channel *ch = &channels[i];
        if (ch->transfers != ch->limit) fail("transfer count mismatch");
        if (ch->len != ch->initial_len) fail("FIFO occupancy changed");
        if (ch->len) continue;
        if (ch->head != ch->tail) fail("inconsistent empty FIFO");
        for (size_t j = 0; j < ch->cap; ++j)
            if (ch->buf[j]) fail("non-zero empty FIFO slot");
    }
}
