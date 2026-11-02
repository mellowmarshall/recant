; MXOR rd, [ra]: rd ^= the data word at the address in ra.
.mem 2
.data 0, 0x1234, 0xff00
.expect run THalt 3
.expect reg r1 1
.expect reg r2 0xed34
.expect back TPc 3
        MXOR r2, [r1]       ; r1 = 0: r2 = 0x1234
        ADDI r1, 1
        MXOR r2, [r1]       ; r2 = 0x1234 ^ 0xff00 (the last data word)
        HALT
