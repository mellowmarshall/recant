; TNull: IN_EXCH needs its register 0 (checked before the input).
.input 1
.expect run TNull 1
.expect reg r1 2
.expect back TPc 1
        ADDI    r1, 2
        IN_EXCH r1
        HALT
