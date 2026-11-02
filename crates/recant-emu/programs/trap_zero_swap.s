; TZero: both registers of SWAP are write targets; the second is checked
; after the alias check.
.reg r1, 4
.expect run TZero 0
.expect back TPc 0
        SWAP  r1, r0
        HALT
