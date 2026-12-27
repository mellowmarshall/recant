
static Policy parse_policy(const char *s) {
    if (!strcmp(s, "round_robin")) return ROUND;
    if (!strcmp(s, "reverse_round_robin")) return REVERSE;
    if (!strcmp(s, "producer_first")) return PRODUCER;
    if (!strcmp(s, "consumer_first") || !strcmp(s, "drain_consumer")) return CONSUMER;
    if (!strcmp(s, "clock_driven")) return CLOCK;
    if (!strcmp(s, "highest_channel")) return HIGHEST;
    fail("unknown policy");
    return ROUND;
}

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
            if (i == channel_count || channels[i].len) fail("unknown or repeated channel");
        } else {
            while (i < region_count && regions[i].id != id) ++i;
            if (i == region_count || regions[i].seeded) fail("unknown or repeated region");
            regions[i].seeded = 1;
        }
        for (;;) {
            uint32_t word = decimal(&s);
            if (queue) {
                push(&channels[i], &word, 0);
                channels[i].initial_len = channels[i].len;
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

static void report(int json) {
    size_t transfers = 0;
    if (json) fputs("{\"regions\":[", stdout);
    for (size_t i = 0; i < region_count; ++i) {
        const Region *r = &regions[i];
        if (json && i) putchar(',');
        printf(json ? "{\"id\":%" PRIu32 ",\"name\":" : "r%" PRIu32 " ", r->id);
        strings(r->name);
        printf(json ? ",\"arch\":\"%s\",\"clock_period_ps\":%" PRIu64 ",\"registers\":"
                    : " %s %" PRIu64 " ps registers ", r->arch, r->period);
        words(r->regs, r->words, 0, r->words);
        putchar(json ? '}' : '\n');
    }
    if (json) fputs("],\"channels\":[", stdout);
    for (size_t i = 0; i < channel_count; ++i) {
        const Channel *ch = &channels[i];
        if (json && i) putchar(',');
        printf(json ? "{\"id\":%" PRIu32 ",\"name\":" : "c%" PRIu32 " ", ch->id);
        strings(ch->name);
        printf(json ? ",\"src\":%" PRIu32 ",\"dst\":%" PRIu32 ",\"capacity\":%zu,\"queue\":"
                    : " r%" PRIu32 " -> r%" PRIu32 " capacity %zu queue ", ch->src, ch->dst, ch->cap);
        words(ch->buf, ch->len, ch->head, ch->cap);
        fputs(json ? ",\"transfers\":" : " transfers ", stdout);
        words(ch->log, ch->transfers, 0, ch->limit);
        transfers += ch->transfers;
        putchar(json ? '}' : '\n');
    }
    if (json) fputs("],\"commits\":[", stdout);
    for (size_t i = 0; i < commit_limit; ++i) {
        if (json && i) putchar(',');
        printf(json ? "{\"channel_id\":%" PRIu32 ",\"word\":%" PRIu32 "}"
                    : "commit c%" PRIu32 " %" PRIu32 "\n", receipts[i].channel_id, receipts[i].word);
    }
    printf(json ? "],\"steps\":%zu,\"transfers\":%zu,\"schedule\":"
                : "steps %zu transfers %zu schedule ", step_count, transfers);
    words(schedule, step_count, 0, step_count);
    fputs(json ? ",\"cost\":" : "\n", stdout);
    strings(json ? cost_json : cost_text);
    if (json) putchar('}');
}

int main(int argc, char **argv) {
    Policy policy = ROUND, inverse = ROUND;
    int json = 0, backward = 0, roundtrip = 0, specified = 0;
    const char *input = NULL, *queue = NULL;
    for (int i = 1; i < argc; ++i) {
        const char *arg = argv[i];
        if (!strcmp(arg, "--backward")) backward = 1;
        else if (!strcmp(arg, "--roundtrip")) roundtrip = 1;
        else if (!strcmp(arg, "--json")) json = 1;
        else if (i + 1 >= argc) fail("unknown option or missing value");
        else if (!strcmp(arg, "--policy")) policy = parse_policy(argv[++i]);
        else if (!strcmp(arg, "--backward-policy")) {
            inverse = parse_policy(argv[++i]);
            specified = 1;
        } else if (!strcmp(arg, "--input") && !input) input = argv[++i];
        else if (!strcmp(arg, "--queue") && !queue) queue = argv[++i];
        else fail("unknown or repeated option");
    }
    if (roundtrip && (backward || queue)) fail("roundtrip needs forward mode and empty queues");
    if (commit_limit && (backward || roundtrip)) fail("cannot invert a Commit horizon");
    if (!specified) inverse = policy;

    for (size_t i = 0; i < region_count; ++i) {
        regions[i].regs = storage(regions[i].words);
        if (roundtrip) regions[i].initial = storage(regions[i].words);
    }
    for (size_t i = 0; i < channel_count; ++i) {
        channels[i].buf = storage(channels[i].cap);
        channels[i].log = storage(channels[i].limit);
    }
    if (input) seed(input, 0);
    if (queue) seed(queue, 1);
    if (roundtrip) {
        for (size_t i = 0; i < region_count; ++i) {
            Region *r = &regions[i];
            memcpy(r->initial, r->regs, r->words * sizeof(uint32_t));
        }
    }
    run(backward ? inverse : policy, backward);
    if (roundtrip) fputs(json ? "{\"forward\":" : "forward\n", stdout);
    report(json);
    if (roundtrip) {
        run(inverse, 1);
        for (size_t i = 0; i < region_count; ++i) {
            Region *r = &regions[i];
            if (memcmp(r->initial, r->regs, r->words * sizeof(uint32_t)))
                fail("roundtrip register mismatch");
        }
        fputs(json ? ",\"backward\":" : "backward\n", stdout);
        report(json);
        fputs(json ? ",\"restored\":true}" : "restored", stdout);
    }
    putchar('\n');
    return ferror(stdout) ? EXIT_FAILURE : EXIT_SUCCESS;
}
