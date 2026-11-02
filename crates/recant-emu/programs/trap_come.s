; TCome: a jump that lands on an instruction other than a come-from or
; SWAPBR (BR is not 0 there).
.expect run TCome 1
.expect br 2
.expect pc 2
.expect back TPc 1
        BRA   2
        HALT
        ADDI  r1, 1
        HALT
