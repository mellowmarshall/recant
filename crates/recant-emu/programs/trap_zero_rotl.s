; TZero: ROTL writes rd, so rd must not be r0.
.expect run TZero 0
.expect back TPc 0
        ROTL  r0, 3
        HALT
