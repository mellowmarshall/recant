
static void allocate(void) {
    if (!atomic_is_lock_free(&cli.inactive) || !atomic_is_lock_free(&cli.wakeups) ||
        !atomic_is_lock_free(&cli.abort_flag) || !atomic_is_lock_free(&cli.started)) fail("lock-free atomics required");
    for (size_t i = 0; i < region_count; ++i) {
        Region *r = &regions[i];
        if (!atomic_is_lock_free(&r->parked_pc)) fail("lock-free actor positions required");
        r->regs = storage(r->words);
        r->initial = storage(r->words);
    }
    for (size_t i = 0; i < channel_count; ++i) {
        Channel *ch = &channels[i];
        if (!atomic_is_lock_free(&ch->produced) || !atomic_is_lock_free(&ch->consumed))
            fail("lock-free FIFO cursors required");
        if (ch->limit > (SIZE_MAX - ch->cap) / 2) fail("FIFO index overflow");
        ch->buf = storage(ch->cap);
        ch->log = storage(ch->limit);
        if (ch->receipt_limit) ch->commits = storage(ch->receipt_limit);
    }
}

static void reset(void) {
    for (size_t i = 0; i < region_count; ++i) {
        Region *r = &regions[i];
        memcpy(r->regs, r->initial, r->words * sizeof(uint32_t));
    }
    for (size_t i = 0; i < channel_count; ++i) {
        Channel *ch = &channels[i];
        if (ch->initial) memcpy(ch->buf, ch->initial, ch->cap * sizeof(uint32_t));
        atomic_store(&ch->consumed, ch->limit);
        atomic_store(&ch->produced, ch->limit + ch->initial_len);
    }
}

static void report(int json, uint32_t repeat) {
    size_t transfers = 0, committed = 0;
    if (json) fputs("{\"regions\":[", stdout);
    for (size_t i = 0; i < region_count; ++i) {
        const Region *r = &regions[i];
        if (json && i) putchar(',');
        report_region(json, r, r->launches[cli.inverse]);
    }
    if (json) fputs("],\"channels\":[", stdout);
    for (size_t i = 0; i < channel_count; ++i) {
        const Channel *ch = &channels[i];
        if (json && i) putchar(',');
        report_channel(json, ch, atomic_load(&ch->consumed) % ch->cap);
        transfers += ch->transfers;
    }
    if (json) fputs("],\"commits\":[", stdout);
    for (size_t i = 0; i < channel_count; ++i) {
        const Channel *ch = &channels[i];
        for (size_t j = 0; j < ch->committed; ++j) {
            if (json && committed++) putchar(',');
            report_commit(json, ch->id, ch->commits[j]);
        }
    }
    printf(json ? "],\"steps\":%zu,\"transfers\":%zu,\"repeat\":%" PRIu32
                  ",\"total_transfers\":%" PRIu64 ",\"backpressure_spins\":%" PRIu64 ",\"cost\":"
                : "steps %zu transfers %zu repeat %" PRIu32
                  " total transfers %" PRIu64 " backpressure spins %" PRIu64 "\n",
           step_count, transfers, repeat, (uint64_t)transfers * repeat, cli.spins[cli.inverse]);
    strings(json ? cost_json : cost_text);
    if (json) putchar('}');
}

int main(int argc, char **argv) {
    int json = 0, backward = 0, roundtrip = 0;
    const char *input = NULL, *queue = NULL;
    uint32_t repeat = 0;
    for (int i = 1; i < argc; ++i) {
        const char *arg = argv[i];
        if (!strcmp(arg, "--backward")) backward = 1;
        else if (!strcmp(arg, "--roundtrip")) roundtrip = 1;
        else if (!strcmp(arg, "--json")) json = 1;
        else if (i + 1 >= argc) fail("unknown option or missing value");
        else if (!strcmp(arg, "--input") && !input) input = argv[++i];
        else if (!strcmp(arg, "--queue") && !queue) queue = argv[++i];
        else if (!strcmp(arg, "--repeat") && !repeat) {
            const char *s = argv[++i];
            repeat = decimal(&s);
            if (!repeat || *s) fail("invalid repeat count");
        } else fail("unknown or repeated option");
    }
    if (!repeat) repeat = 1;
    if (roundtrip && (backward || queue)) fail("roundtrip needs forward mode and empty queues");
    if (commit_limit && (backward || roundtrip)) fail("cannot invert a Commit horizon");
    if (step_count > UINT64_MAX / repeat) fail("transfer total overflow");

    allocate();
    if (input) seed(input, 0);
    if (queue) seed(queue, 1);
    for (size_t i = 0; i < region_count; ++i) {
        Region *r = &regions[i];
        memcpy(r->initial, r->regs, r->words * sizeof(uint32_t));
    }
    for (uint32_t left = repeat; left; --left) {
        reset();
        run(backward);
        if (left == 1) {
            if (roundtrip) fputs(json ? "{\"forward\":" : "forward\n", stdout);
            report(json, repeat);
        }
        if (!roundtrip) continue;
        run(1);
        for (size_t i = 0; i < region_count; ++i) {
            Region *r = &regions[i];
            if (memcmp(r->initial, r->regs, r->words * sizeof(uint32_t)))
                fail("roundtrip register mismatch");
        }
        if (left == 1) {
            fputs(json ? ",\"backward\":" : "backward\n", stdout);
            report(json, repeat);
            fputs(json ? ",\"restored\":true}" : "restored", stdout);
        }
    }
    putchar('\n');
    fflush(stdout);
    return ferror(stdout) ? EXIT_FAILURE : EXIT_SUCCESS;
}
