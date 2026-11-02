; ADD rd, rs: rd += rs, modulo 2^32.
.reg r1, 7
.reg r2, -3
.reg r4, 0xffffffff
.expect run THalt 4
.expect reg r1 4
.expect reg r2 1
.expect reg r3 1
.expect reg r4 0
.expect back TPc 4
        ADD  r1, r2         ; 7 + -3 = 4
        ADD  r2, r1         ; -3 + 4 = 1
        ADD  r3, r2         ; 0 + 1 = 1
        ADD  r4, r2         ; 0xffffffff + 1 wraps to 0
        HALT
