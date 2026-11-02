; WAKEZ rd: wake a NullZero rd (flag 2 -> 0) that is 0. Backward, WAKEZ
; parks it as NullZero (and checks it is 0).
.park r3, 2
.expect run THalt 2
.expect park r3 0
.expect reg r3 2
.expect back TPc 2
        WAKEZ r3
        ADDI  r3, 2
        HALT
