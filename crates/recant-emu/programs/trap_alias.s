; TAlias: ADD rd, rs with rd = rs (r1 += r1 has no inverse).
.reg r1, 3
.expect run TAlias 1
.expect reg r2 1
.expect back TPc 1
        ADDI  r2, 1
        ADD   r1, r1
        HALT
