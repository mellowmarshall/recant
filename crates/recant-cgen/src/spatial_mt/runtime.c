
enum { OK, DEADLOCK, WIDTH, DIRTY_SLOT, LIVE_TARGET, LOG_OVERFLOW, CREATE_FAILED };
static const char *const errors[] = {
    "ok", "DEADLOCK", "word_bits overflow", "non-zero FIFO slot",
    "non-zero destination", "transfer log overflow", "pthread_create failed"
};
static atomic_int abort_flag, started;
static atomic_size_t inactive, wakeups;
static int inverse;
static uint64_t spins[2];

static void stop(int reason) {
    int expected = OK;
    atomic_compare_exchange_strong(&abort_flag, &expected, reason);
}

static int fits(const Channel *ch, uint32_t word) {
    return ch->word_bits >= 32 || !(word >> ch->word_bits);
}

/* The offset reserves one index for every possible reverse push. Even an
   inverse-only traversal can count down without wrapping through SIZE_MAX. */
static void seed_word(Channel *ch, uint32_t word) {
    if (ch->initial_len == ch->cap) fail("full channel");
    if (!fits(ch, word)) fail("word_bits overflow");
    if (!ch->initial) ch->initial = storage(ch->cap);
    ch->initial[(ch->limit + ch->initial_len++) % ch->cap] = word;
}

static int pushes(Kind kind) {
    return kind == SEND || kind == UNRECV;
}

/* Each actor owns one cursor. Acquiring the other end observes the peer's
   last write or clear before slot reuse. A ready step stays ready until
   this actor takes it, since its peer can only add tokens or add credits. */
static int ready(const Op *op) {
    const Channel *ch = &channels[op->operand];
    size_t prod = atomic_load_explicit(&ch->produced, memory_order_acquire);
    size_t cons = atomic_load_explicit(&ch->consumed, memory_order_acquire);
    return pushes(op->kind) ? prod - cons < ch->cap : prod != cons;
}

/* Inactive = waiting + finished. A waiter may already have a token or
   credit, so check every parked instruction before diagnosing deadlock.
   A wakeup first withdraws from inactive, then increments wakeups BEFORE
   changing any slot, cursor or parked PC. If either check fails, a later
   last arrival will check again. There is at most one wakeup per step,
   so the generation cannot wrap. No worker waits for this scan. */
static void park(Region *r, size_t pc) {
    atomic_store(&r->parked_pc, pc);
    if (atomic_fetch_add(&inactive, 1) + 1 != region_count) return;
    size_t generation = atomic_load(&wakeups);
    if (atomic_load(&inactive) != region_count) return;
    int blocked = 0;
    for (size_t i = 0; i < region_count; ++i) {
        const Region *other = &regions[i];
        size_t pending = atomic_load(&other->parked_pc);
        if (pending == other->count) continue;
        if (ready(&other->trace[pending])) return;
        blocked = 1;
    }
    if (blocked && atomic_load(&wakeups) == generation) stop(DEADLOCK);
}

static int await_credit_or_token(Region *r, size_t pc) {
    const Op *op = &r->trace[pc];
    if (ready(op)) return 1;
    park(r, pc);
    while (!atomic_load(&abort_flag)) {
        ++r->spins;
        if (ready(op)) {
            atomic_fetch_sub(&inactive, 1);
            atomic_fetch_add(&wakeups, 1);
            return 1;
        }
        sched_yield();
    }
    return 0;
}

/* Forward Send publishes at the tail, Recv/Commit retire at the head.
   Unrecv publishes before the head, Unsend retires before the tail.
   Only the actor that pops touches the log of a channel. */
static void transfer(Region *r, size_t pc) {
    const Op *op = &r->trace[pc];
    Channel *ch = &channels[op->operand];
    uint32_t *reg = op->kind == COMMIT ? NULL : &r->regs[op->reg];
    if (!await_credit_or_token(r, pc)) return;
    int owns_produced = op->kind == SEND || op->kind == UNSEND;
    int reverse = op->kind == UNSEND || op->kind == UNRECV;
    atomic_size_t *cursor = owns_produced ? &ch->produced : &ch->consumed;
    size_t pos = atomic_load_explicit(cursor, memory_order_relaxed);
    uint32_t *slot = &ch->buf[(reverse ? pos - 1 : pos) % ch->cap];
    if (pushes(op->kind)) {
        if (!fits(ch, *reg)) { stop(WIDTH); return; }
        if (*slot) { stop(DIRTY_SLOT); return; }
        *slot = *reg;
        *reg = 0;
    } else {
        if (reg && *reg) { stop(LIVE_TARGET); return; }
        if (ch->transfers >= ch->limit || (!reg && ch->committed >= ch->receipt_limit)) {
            stop(LOG_OVERFLOW);
            return;
        }
        if (reg) *reg = *slot;
        else ch->commits[ch->committed++] = *slot;
        ch->log[ch->transfers++] = *slot;
        *slot = 0;
    }
    atomic_store_explicit(cursor, reverse ? pos - 1 : pos + 1, memory_order_release);
}

static void *actor(void *arg) {
    Region *r = arg;
    while (!atomic_load(&started)) sched_yield();
    ++r->launches[inverse];
    for (size_t i = 0; i < r->count && !atomic_load(&abort_flag); ++i) {
        const Op *op = &r->trace[i];
        switch (op->kind) {
        case SEND: case RECV: case COMMIT: case UNSEND: case UNRECV:
            transfer(r, i);
            break;
        default:
            execute_local(r, op);
        }
    }
    if (!atomic_load(&abort_flag)) park(r, r->count);
    return NULL;
}

static void check_channels(void) {
    size_t committed = 0;
    for (size_t i = 0; i < channel_count; ++i) {
        Channel *ch = &channels[i];
        size_t cons = atomic_load(&ch->consumed), prod = atomic_load(&ch->produced);
        if (prod - cons != ch->initial_len) fail("FIFO occupancy changed");
        if (ch->transfers != ch->limit) fail("transfer count mismatch");
        for (size_t j = ch->initial_len; j < ch->cap; ++j)
            if (ch->buf[(cons + j) % ch->cap]) fail("non-zero empty FIFO slot");
        if (ch->committed != ch->receipt_limit) fail("channel commit count mismatch");
        committed += ch->committed;
    }
    if (committed != commit_limit) fail("commit count mismatch");
}

/* The start gate keeps even empty traces alive until all threads exist.
   Joining the whole phase precedes reporting, reset and all inverse work. */
static void run(int backward) {
    static size_t order[sizeof regions / sizeof *regions];
    inverse = backward;
    atomic_store(&started, 0);
    atomic_store(&inactive, 0);
    atomic_store(&wakeups, 0);
    for (size_t i = 0; i < channel_count; ++i) {
        channels[i].transfers = 0;
        channels[i].committed = 0;
    }
    for (size_t i = 0; i < region_count; ++i) {
        Region *r = &regions[i];
        r->trace = r->code + (backward ? r->count : 0);
        r->spins = 0;
        size_t j = (size_t)rand() % (i + 1);
        order[i] = order[j];
        order[j] = i;
    }
    size_t live = 0;
    for (; live < region_count; ++live) {
        Region *r = &regions[order[live]];
        if (pthread_create(&r->thread, NULL, actor, r)) {
            stop(CREATE_FAILED);
            break;
        }
    }
    atomic_store(&started, 1);
    for (size_t i = 0; i < live; ++i) {
        Region *r = &regions[order[i]];
        if (pthread_join(r->thread, NULL)) fail("pthread_join failed");
        spins[backward] += r->spins;
    }
    int error = atomic_load(&abort_flag);
    if (error) fail(errors[error]);
    check_channels();
}
