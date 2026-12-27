
static int execute_local(Region *r, const Op *op) {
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
        return 0;
    }
    return 1;
}
