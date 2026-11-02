; TCome: a jump that lands on PARK.
.expect run TCome 1
.expect park r1 0
.expect back TPc 1
        BRA   2
        HALT
        PARK  r1
        HALT
