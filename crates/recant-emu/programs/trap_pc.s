; TPc: a jump past the end of program memory. The BRA runs (BR = 100, PC =
; 101); the next step has no instruction to fetch.
.expect run TPc 2
.expect pc 101
.expect br 100
.expect back TPc 2
        ADDI  r1, 1
        BRA   100
