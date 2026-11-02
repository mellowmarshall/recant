; TZero: ROTR writes rd, so rd must not be r0, even for sh = 0.
.expect run TZero 0
.expect back TPc 0
        ROTR  r0, 0
        HALT
