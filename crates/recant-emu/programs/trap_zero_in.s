; TZero: IN_EXCH writes its register (input is available).
.input 3
.expect run TZero 0
.expect back TPc 0
        IN_EXCH r0
        HALT
