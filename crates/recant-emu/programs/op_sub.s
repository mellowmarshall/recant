; SUB rd, rs: rd -= rs, modulo 2^32.
.reg r1, 10
.reg r2, 3
.expect run THalt 3
.expect reg r1 7
.expect reg r2 -4
.expect reg r3 4
.expect back TPc 3
        SUB  r1, r2         ; 10 - 3 = 7
        SUB  r2, r1         ; 3 - 7 = -4
        SUB  r3, r2         ; 0 - -4 = 4
        HALT
