
static const char *const errors[] = {
    "ok", "DEADLOCK", "word_bits overflow", "non-zero FIFO slot",
    "non-zero destination", "transfer log overflow", "pthread_create failed", "invalid operation"
};

static Context cli = { .actors = regions, .rings = channels };

/* The offset reserves one index for every possible reverse push. Even an
   inverse-only traversal can count down without wrapping through SIZE_MAX. */
static void seed_word(Channel *ch, uint32_t word) {
    if (ch->initial_len == ch->cap) fail("full channel");
    if (!fits(ch, word)) fail("word_bits overflow");
    if (!ch->initial) ch->initial = storage(ch->cap);
    ch->initial[(ch->limit + ch->initial_len++) % ch->cap] = word;
}

static void check_channels(void) {
    const char *reason = channel_error(channels);
    if (reason) fail(reason);
}

static void run(int backward) {
    static size_t order[sizeof regions / sizeof *regions];
    for (size_t i = 0; i < region_count; ++i) {
        size_t j = (size_t)rand() % (i + 1);
        order[i] = order[j];
        order[j] = i;
    }
    int error = execute_phase(&cli, backward, order);
    if (error) fail(errors[error]);
    check_channels();
}
