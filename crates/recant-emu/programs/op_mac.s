; MAC rd, ra, rb: rd += ra * rb, low 32 bits.
.reg r1, 6
.reg r2, 7
.reg r4, 0x10000
.reg r6, -3
.expect run THalt 4
.expect reg r3 66
.expect reg r5 0
.expect back TPc 4
        MAC  r3, r1, r2     ; 42
        MAC  r3, r1, r2     ; 84
        MAC  r5, r4, r4     ; 2^32 keeps only its low 32 bits: 0
        MAC  r3, r6, r1     ; 84 + -18 = 66
        HALT
