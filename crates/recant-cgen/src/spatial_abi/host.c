
const @_metadata *@_info(void) {
    return &metadata;
}

const char *@_status_str(int status) {
    static const char *const names[] = {
        "OK", "ERR_NULL", "ERR_BOUNDS", "ERR_COMMIT_IRREVERSIBLE", "ERR_DEADLOCK",
        "ERR_ZERO_TARGET", "ERR_WORD_WIDTH", "ERR_THREAD", "ERR_ROUNDTRIP_MISMATCH"
    };
    return (unsigned)status < sizeof names / sizeof *names ? names[status] : "UNKNOWN";
}

static @_status validate(const @_state *s, const @_telemetry *out, int inverse) {
    if (!s || !out) return @_ERR_NULL;
    if (inverse && commit_limit != 0) return @_ERR_COMMIT_IRREVERSIBLE;
    if ((metadata.register_count && !s->registers) ||
        (channel_count && (!s->lengths || !s->queues)) ||
        (commit_limit && !s->receipts)) return @_ERR_NULL;
    if (s->register_count < metadata.register_count ||
        s->queue_capacity < metadata.queue_capacity ||
        s->channel_count < channel_count ||
        s->receipt_capacity < commit_limit) return @_ERR_BOUNDS;
    size_t offset = 0;
    for (size_t i = 0; i < channel_count; ++i) {
        const Channel *ch = &channels[i];
        if (s->lengths[i] > ch->cap) return @_ERR_BOUNDS;
        for (size_t j = 0; j < s->lengths[i]; ++j) {
            if (!fits(ch, s->queues[offset + j])) return @_ERR_WORD_WIDTH;
        }
        offset += ch->cap;
    }
    return @_OK;
}

static @_status prepare(Context *ctx, uint32_t *data, const @_state *s) {
    if (!atomic_is_lock_free(&ctx->abort_flag) || !atomic_is_lock_free(&ctx->started) ||
        !atomic_is_lock_free(&ctx->inactive) || !atomic_is_lock_free(&ctx->wakeups))
        return @_ERR_THREAD;
    memcpy(ctx->actors, regions, sizeof regions);
    memcpy(ctx->rings, channels, sizeof channels);
    if (metadata.register_count)
        memcpy(data, s->registers, metadata.register_count * sizeof *data);
    for (size_t i = 0; i < region_count; ++i) {
        Region *r = &ctx->actors[i];
        if (!atomic_is_lock_free(&r->parked_pc) || !atomic_is_lock_free(&r->done))
            return @_ERR_THREAD;
        r->regs = data;
        data += r->words;
    }
    size_t offset = 0;
    for (size_t i = 0; i < channel_count; ++i) {
        Channel *ch = &ctx->rings[i];
        if (!atomic_is_lock_free(&ch->produced) || !atomic_is_lock_free(&ch->consumed))
            return @_ERR_THREAD;
        ch->buf = data;
        data += ch->cap;
        ch->log = data;
        data += ch->limit;
        ch->commits = data;
        data += ch->receipt_limit;
        ch->initial_len = s->lengths[i];
        atomic_store(&ch->consumed, ch->limit);
        atomic_store(&ch->produced, ch->limit + ch->initial_len);
        for (size_t j = 0; j < ch->initial_len; ++j)
            ch->buf[(ch->limit + j) % ch->cap] = s->queues[offset + j];
        offset += ch->cap;
    }
    return @_OK;
}

static @_status traverse(Context *ctx, int backward, @_telemetry *t) {
    switch (execute_phase(ctx, backward, NULL)) {
    case OK: break;
    case DEADLOCK: return @_ERR_DEADLOCK;
    case WIDTH: return @_ERR_WORD_WIDTH;
    case LIVE_TARGET: return @_ERR_ZERO_TARGET;
    case CREATE_FAILED: return @_ERR_THREAD;
    case LOG_OVERFLOW: return @_ERR_BOUNDS;
    default: return @_ERR_ROUNDTRIP_MISMATCH;
    }
    if (channel_error(ctx->rings)) return @_ERR_ROUNDTRIP_MISMATCH;
    t->backpressure_spins += ctx->spins[backward];
    for (size_t i = 0; i < channel_count; ++i) {
        const Channel *ch = &ctx->rings[i];
        if (backward) t->backward_transfers += ch->transfers;
        else t->forward_transfers += ch->transfers;
        t->commit_receipts += ch->committed;
    }
    return @_OK;
}

static int restored(const Context *ctx, const uint32_t *data, const @_state *s) {
    if (metadata.register_count && memcmp(data, s->registers, metadata.register_count * sizeof *data))
        return 0;
    size_t offset = 0;
    for (size_t i = 0; i < channel_count; ++i) {
        const Channel *ch = &ctx->rings[i];
        size_t head = atomic_load(&ch->consumed);
        for (size_t j = 0; j < ch->initial_len; ++j)
            if (ch->buf[(head + j) % ch->cap] != s->queues[offset + j]) return 0;
        offset += ch->cap;
    }
    return 1;
}

static void publish(const Context *ctx, const uint32_t *data, const @_state *s) {
    if (metadata.register_count)
        memcpy(s->registers, data, metadata.register_count * sizeof *data);
    size_t offset = 0, receipt = 0;
    for (size_t i = 0; i < channel_count; ++i) {
        const Channel *ch = &ctx->rings[i];
        size_t head = atomic_load(&ch->consumed);
        for (size_t j = 0; j < ch->initial_len; ++j)
            s->queues[offset + j] = ch->buf[(head + j) % ch->cap];
        for (size_t j = 0; j < ch->committed; ++j)
            s->receipts[receipt++] = (@_receipt){ch->id, ch->commits[j]};
        offset += ch->cap;
    }
}

static @_status invoke(const @_state *s, @_telemetry *out, int backward, int roundtrip) {
    @_status status = validate(s, out, backward || roundtrip);
    if (status != @_OK) return status;
    Context ctx = { .actors = malloc(sizeof regions), .rings = malloc(sizeof channels) };
    uint32_t *data = calloc(storage_words ? storage_words : 1, sizeof *data);
    @_telemetry t = costs;
    status = ctx.actors && ctx.rings && data ? prepare(&ctx, data, s) : @_ERR_BOUNDS;
    if (status == @_OK) status = traverse(&ctx, backward, &t);
    if (status == @_OK && roundtrip) {
        status = traverse(&ctx, 1, &t);
        if (status == @_OK && !restored(&ctx, data, s)) status = @_ERR_ROUNDTRIP_MISMATCH;
    }
    if (status == @_OK) {
        publish(&ctx, data, s);
        *out = t;
    }
    free(data);
    free(ctx.rings);
    free(ctx.actors);
    return status;
}

@_status @_run_forward(const @_state *s, @_telemetry *out) {
    return invoke(s, out, 0, 0);
}

@_status @_run_backward(const @_state *s, @_telemetry *out) {
    return invoke(s, out, 1, 0);
}

@_status @_run_roundtrip(const @_state *s, @_telemetry *out) {
    return invoke(s, out, 0, 1);
}
