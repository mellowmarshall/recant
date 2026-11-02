; XOR rd, rs: rd ^= rs. Three XORs exchange two registers.
.reg r1, 0x0f0f
.reg r2, 0x00ff
.expect run THalt 3
.expect reg r1 0x00ff
.expect reg r2 0x0f0f
.expect back TPc 3
        XOR  r1, r2
        XOR  r2, r1
        XOR  r1, r2
        HALT
