
static uint32_t decimal(const char **s) {
    uint32_t word = 0;
    if (**s < '0' || **s > '9') fail("expected an unsigned decimal word");
    while (**s >= '0' && **s <= '9') {
        unsigned digit = (unsigned)(*(*s)++ - '0');
        if (word > (UINT32_MAX - digit) / 10) fail("decimal word overflow");
        word = word * 10 + digit;
    }
    return word;
}

static void seed(const char *s, int queue) {
    for (;;) {
        if (*s++ != (queue ? 'c' : 'r')) fail("invalid input prefix");
        uint32_t id = decimal(&s);
        if (*s++ != ':') fail("missing input separator");
        size_t i = 0, n = 0;
        if (queue) {
            while (i < channel_count && channels[i].id != id) ++i;
            if (i == channel_count || channels[i].initial_len) fail("unknown or repeated channel");
        } else {
            while (i < region_count && regions[i].id != id) ++i;
            if (i == region_count || regions[i].seeded) fail("unknown or repeated region");
            regions[i].seeded = 1;
        }
        for (;;) {
            uint32_t word = decimal(&s);
            if (queue) {
                seed_word(&channels[i], word);
            } else {
                if (n >= regions[i].words) fail("too many registers");
                regions[i].regs[n++] = word;
            }
            if (*s != ',') break;
            ++s;
        }
        if (!*s) return;
        if (*s++ != ';') fail("invalid input delimiter");
    }
}

static void strings(const char *const *parts) {
    while (*parts) fputs(*parts++, stdout);
}

static void words(const uint32_t *data, size_t len, size_t start, size_t cap) {
    putchar('[');
    for (size_t i = 0; i < len; ++i) {
        if (i) putchar(',');
        printf("%" PRIu32, data[start]);
        start = next_slot(start, cap);
    }
    putchar(']');
}

static void report_region(int json, const Region *r, uint64_t threads) {
    printf(json ? "{\"id\":%" PRIu32 ",\"name\":" : "r%" PRIu32 " ", r->id);
    strings(r->name);
    printf(json ? ",\"arch\":\"%s\",\"clock_period_ps\":%" PRIu64
                : " %s %" PRIu64 " ps", r->arch, r->period);
    if (threads) printf(json ? ",\"threads\":%" PRIu64 : " threads %" PRIu64, threads);
    fputs(json ? ",\"registers\":" : " registers ", stdout);
    words(r->regs, r->words, 0, r->words);
    putchar(json ? '}' : '\n');
}

static void report_channel(int json, const Channel *ch, size_t head) {
    printf(json ? "{\"id\":%" PRIu32 ",\"name\":" : "c%" PRIu32 " ", ch->id);
    strings(ch->name);
    printf(json ? ",\"src\":%" PRIu32 ",\"dst\":%" PRIu32 ",\"capacity\":%zu,\"queue\":"
                : " r%" PRIu32 " -> r%" PRIu32 " capacity %zu queue ", ch->src, ch->dst, ch->cap);
    words(ch->buf, ch->initial_len, head, ch->cap);
    fputs(json ? ",\"transfers\":" : " transfers ", stdout);
    words(ch->log, ch->transfers, 0, ch->limit);
    putchar(json ? '}' : '\n');
}

static void report_commit(int json, uint32_t id, uint32_t word) {
    printf(json ? "{\"channel_id\":%" PRIu32 ",\"word\":%" PRIu32 "}"
                : "commit c%" PRIu32 " %" PRIu32 "\n", id, word);
}
