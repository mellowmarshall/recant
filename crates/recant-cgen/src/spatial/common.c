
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

static void execute_local(Region *r, const Op *op) {
    uint32_t *reg = &r->regs[op->reg];
    size_t b = op->operand;
    switch (op->kind) {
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
    default:
        fail("expected a local operation");
    }
}
