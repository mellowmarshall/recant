; Check order backward: the operand check (TPark) comes before the
; horizon: the step back onto BURN r5 with r5 parked stops with TPark.
.dir bwd
.pc 1
.park r5, 1
.expect run TPark 0
.expect back THalt 0
        BURN  r5
        HALT
