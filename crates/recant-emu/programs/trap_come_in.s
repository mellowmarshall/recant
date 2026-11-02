; TCome: a jump that lands on IN_EXCH (input is available and the register
; is 0, so only the BR check can fire).
.input 9
.expect run TCome 1
.expect reg r1 0
.expect back TPc 1
        BRA   2
        HALT
        IN_EXCH r1
        HALT
