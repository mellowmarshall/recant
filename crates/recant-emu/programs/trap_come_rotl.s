; TCome: a jump that lands on ROTL.
.reg r1, 1
.expect run TCome 1
.expect reg r1 1
.expect back TPc 1
        BRA   2
        HALT
        ROTL  r1, 1
        HALT
