; TPark backward: the backward form of WAKEZ parks as NullZero, so its
; operand check needs the flag 0; r1 is parked at the peak (flag 1).
.dir bwd
.pc 1
.park r1, 1
.expect run TPark 0
.expect park r1 1
.expect back THalt 0
        WAKEZ r1
        HALT
