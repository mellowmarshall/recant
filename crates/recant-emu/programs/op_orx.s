; ORX rd, ra, rb: rd ^= ra | rb.
.reg r1, 0b1100
.reg r2, 0b1010
.reg r3, 0xff
.expect run THalt 1
.expect reg r3 0xf1
.expect back TPc 1
        ORX  r3, r1, r2     ; 0xff ^ 0b1110
        HALT
