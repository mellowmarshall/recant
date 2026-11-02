; TCome: a jump that lands on WAKE (r1 parked, so only BR is wrong).
.park r1, 1
.expect run TCome 1
.expect park r1 1
.expect back TPc 1
        BRA   2
        HALT
        WAKE  r1
        HALT
