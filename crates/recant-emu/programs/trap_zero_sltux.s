; TZero: SLTUX writes rd, so rd must not be r0.
.reg r1, 1
.reg r2, 2
.expect run TZero 0
.expect back TPc 0
        SLTUX r0, r1, r2
        HALT
