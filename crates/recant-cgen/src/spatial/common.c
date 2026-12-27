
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

static size_t next_slot(size_t pos, size_t cap) {
    return (pos + 1) % cap;
}
