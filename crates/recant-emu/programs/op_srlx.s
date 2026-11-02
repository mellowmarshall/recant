; SRLX rd, ra, sh: rd ^= ra >> sh (logical: zeros shift in).
.reg r1, 0x80000001
.expect run THalt 2
.expect reg r2 0x40000001
.expect back TPc 2
        SRLX r2, r1, 1      ; 0x40000000
        SRLX r2, r1, 31     ; ^ 1
        HALT
