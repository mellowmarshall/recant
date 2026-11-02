; TCome: a jump that lands on OUT_COMMIT.
.expect run TCome 1
.expect out
.expect back TPc 1
        BRA   2
        HALT
        OUT_COMMIT r1
        HALT
