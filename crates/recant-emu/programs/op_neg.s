; NEG rd: rd := -rd (two's complement); 0 and 0x80000000 are fixed points.
.reg r1, 5
.reg r3, 0x80000000
.expect run THalt 3
.expect reg r1 -5
.expect reg r2 0
.expect reg r3 0x80000000
.expect back TPc 3
        NEG  r1
        NEG  r2
        NEG  r3
        HALT
