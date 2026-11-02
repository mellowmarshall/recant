; SLLX rd, ra, sh: rd ^= ra << sh.
.reg r1, 0x80000001
.expect run THalt 3
.expect reg r2 0x80000002
.expect reg r3 0x80000001
.expect back TPc 3
        SLLX r2, r1, 1      ; 0x00000002: the top bit falls off
        SLLX r2, r1, 31     ; ^ 0x80000000
        SLLX r3, r1, 0
        HALT
