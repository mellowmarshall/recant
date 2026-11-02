; TCome: a jump that lands on BURN.
.reg r1, 4
.expect run TCome 1
.expect reg r1 4
.expect back TPc 1
        BRA   2
        HALT
        BURN  r1
        HALT
