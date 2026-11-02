; CBGTZ rs, off16: the come-from of a BGTZ loop. r2 := 3 + 2 + 1.
.reg r1, 3
.expect run THalt 12
.expect reg r1 0
.expect reg r2 6
.expect back TPc 12
top:    CBGTZ r2, back      ; r2 > 0 iff we came from `back`
        ADD   r2, r1
        ADDI  r1, -1
back:   BGTZ  r1, top
        HALT
