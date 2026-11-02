; BGTZ rs, off16: if rs > 0 (signed), BR := off. Positive, negative and
; zero tests, each with its come-from.
.reg r1, 5
.reg r2, -5
.expect run THalt 8
.expect reg r3 6
.expect back TPc 8
f1:     BGTZ  r1, t1        ; 5 > 0: taken
        ADDI  r3, 1         ; skipped
t1:     CBGTZ r1, f1
f2:     BGTZ  r2, t2        ; -5: not taken
        ADDI  r3, 2
t2:     CBGTZ r2, f2
f3:     BGTZ  r0, t3        ; 0: not taken
        ADDI  r3, 4
t3:     CBGTZ r0, f3
        HALT
