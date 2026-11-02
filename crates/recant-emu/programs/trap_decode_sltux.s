; TDecode: SLTUX r1, r2, r3 with reserved bit 0 set is illegal.
.expect run TDecode 0
.expect back TPc 0
        .word 0x80221801    ; opcode 32, rd = 1, ra = 2, rb = 3, bit 0
        HALT
