; CBNZ rs, off16: the come-from of a BNZ loop. r3 := 4 * 6 by repeated
; addition; r3 is 0 only on entry, so the loop top knows how it was reached.
.reg r1, 4
.reg r2, 6
.expect run THalt 16
.expect reg r1 0
.expect reg r3 24
.expect back TPc 16
top:    CBNZ  r3, back      ; came from `back` iff r3 != 0
        ADD   r3, r2
        ADDI  r1, -1
back:   BNZ   r1, top
        HALT
