; TPark backward: the backward form of WAKE parks, so its operand check
; requires the register unparked; r1 is parked.
.dir bwd
.pc 1
.park r1, 1
.expect run TPark 0
.expect back THalt 0
        WAKE  r1
        HALT
