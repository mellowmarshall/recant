
enum { OK, DEADLOCK, WIDTH, DIRTY_SLOT, LIVE_TARGET, LOG_OVERFLOW, CREATE_FAILED, INVALID_STATE };
static void stop(Context *ctx, int reason) {
    int expected = OK;
    atomic_compare_exchange_strong(&ctx->abort_flag, &expected, reason);
}

static int fits(const Channel *ch, uint32_t word) {
    return ch->word_bits >= 32 || !(word >> ch->word_bits);
}

static int pushes(Kind kind) {
    return kind == SEND || kind == UNRECV;
}

/* Each actor owns one cursor. Acquiring the other end observes the peer's
   last write or clear before slot reuse. A ready step stays ready until
   this actor takes it, since its peer can only add tokens or add credits. */
static int ready(const Context *ctx, const Op *op) {
    const Channel *ch = &ctx->rings[op->operand];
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
    Context *ctx = r->ctx;
    atomic_store(&r->parked_pc, pc);
    if (atomic_fetch_add(&ctx->inactive, 1) + 1 != region_count) return;
    size_t generation = atomic_load(&ctx->wakeups);
    if (atomic_load(&ctx->inactive) != region_count) return;
    int blocked = 0;
    for (size_t i = 0; i < region_count; ++i) {
        const Region *other = &ctx->actors[i];
        size_t pending = atomic_load(&other->parked_pc);
        if (pending == other->count) continue;
        if (ready(ctx, &other->trace[pending])) return;
        blocked = 1;
    }
    if (blocked && atomic_load(&ctx->wakeups) == generation) stop(ctx, DEADLOCK);
}

static int await_credit_or_token(Region *r, size_t pc) {
    Context *ctx = r->ctx;
    const Op *op = &r->trace[pc];
    if (ready(ctx, op)) return 1;
    park(r, pc);
    while (!atomic_load(&ctx->abort_flag)) {
        ++r->spins;
        if (ready(ctx, op)) {
            atomic_fetch_sub(&ctx->inactive, 1);
            atomic_fetch_add(&ctx->wakeups, 1);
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
    Context *ctx = r->ctx;
    const Op *op = &r->trace[pc];
    Channel *ch = &ctx->rings[op->operand];
    uint32_t *reg = op->kind == COMMIT ? NULL : &r->regs[op->reg];
    if (!await_credit_or_token(r, pc)) return;
    int owns_produced = op->kind == SEND || op->kind == UNSEND;
    int reverse = op->kind == UNSEND || op->kind == UNRECV;
    atomic_size_t *cursor = owns_produced ? &ch->produced : &ch->consumed;
    size_t pos = atomic_load_explicit(cursor, memory_order_relaxed);
    uint32_t *slot = &ch->buf[(reverse ? pos - 1 : pos) % ch->cap];
    if (pushes(op->kind)) {
        if (!fits(ch, *reg)) { stop(ctx, WIDTH); return; }
        if (*slot) { stop(ctx, DIRTY_SLOT); return; }
        *slot = *reg;
        *reg = 0;
    } else {
        if (reg && *reg) { stop(ctx, LIVE_TARGET); return; }
        if (ch->transfers >= ch->limit || (!reg && ch->committed >= ch->receipt_limit)) {
            stop(ctx, LOG_OVERFLOW);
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
    Context *ctx = r->ctx;
    while (!atomic_load(&ctx->started)) sched_yield();
    ++r->launches[ctx->inverse];
    for (size_t i = 0; i < r->count && !atomic_load(&ctx->abort_flag); ++i) {
        const Op *op = &r->trace[i];
        switch (op->kind) {
        case SEND: case RECV: case COMMIT: case UNSEND: case UNRECV:
            transfer(r, i);
            break;
        default:
            if (!execute_local(r, op)) stop(ctx, INVALID_STATE);
        }
    }
    if (!atomic_load(&ctx->abort_flag)) park(r, r->count);
    atomic_store(&r->done, 1);
    return NULL;
}

static const char *channel_error(const Channel *rings) {
    size_t committed = 0;
    for (size_t i = 0; i < channel_count; ++i) {
        const Channel *ch = &rings[i];
        size_t cons = atomic_load(&ch->consumed), prod = atomic_load(&ch->produced);
        if (prod - cons != ch->initial_len) return "FIFO occupancy changed";
        if (ch->transfers != ch->limit) return "transfer count mismatch";
        for (size_t j = ch->initial_len; j < ch->cap; ++j)
            if (ch->buf[(cons + j) % ch->cap]) return "non-zero empty FIFO slot";
        if (ch->committed != ch->receipt_limit) return "channel commit count mismatch";
        committed += ch->committed;
    }
    if (committed != commit_limit) return "commit count mismatch";
    return NULL;
}

/* The start gate keeps even empty traces alive until all threads exist.
   Joining the whole phase precedes reporting, reset and all inverse work. */
static int execute_phase(Context *ctx, int backward, const size_t *order) {
    ctx->inverse = backward;
    atomic_store(&ctx->abort_flag, OK);
    atomic_store(&ctx->started, 0);
    atomic_store(&ctx->inactive, 0);
    atomic_store(&ctx->wakeups, 0);
    for (size_t i = 0; i < channel_count; ++i) {
        ctx->rings[i].transfers = 0;
        ctx->rings[i].committed = 0;
    }
    for (size_t i = 0; i < region_count; ++i) {
        Region *r = &ctx->actors[i];
        r->trace = r->code + (backward ? r->count : 0);
        r->spins = 0;
        r->ctx = ctx;
        atomic_store(&r->done, 0);
    }
    size_t live = 0;
    for (; live < region_count; ++live) {
        Region *r = &ctx->actors[order ? order[live] : live];
        if (pthread_create(&r->thread, NULL, actor, r)) {
            stop(ctx, CREATE_FAILED);
            break;
        }
    }
    atomic_store(&ctx->started, 1);
    for (size_t i = 0; i < live; ++i) {
        Region *r = &ctx->actors[order ? order[i] : i];
        if (pthread_join(r->thread, NULL)) {
            stop(ctx, CREATE_FAILED);
            while (!atomic_load(&r->done)) sched_yield();
        }
        ctx->spins[backward] += r->spins;
    }
    return atomic_load(&ctx->abort_flag);
}
