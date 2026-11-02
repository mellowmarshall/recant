; ANDX rd, ra, rb: rd ^= ra & rb (ra and rb may be the same register).
.reg r1, 0b1100
.reg r2, 0b1010
.expect run THalt 2
.expect reg r3 0b0100
.expect back TPc 2
        ANDX r3, r1, r2     ; r3 = 0b1000
        ANDX r3, r1, r1     ; r3 ^= 0b1100
        HALT
