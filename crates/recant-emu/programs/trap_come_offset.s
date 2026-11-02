; TCome: a taken come-from whose offset does not match BR (the BNZ jumps +2,
; the CBNZ expects a jump of +1).
.reg r1, 1
.expect run TCome 1
.expect br 2
.expect back TPc 1
        BNZ   r1, 2
        HALT
        CBNZ  r1, 1
        HALT
