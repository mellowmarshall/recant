; TPark backward: the backward form of PARK wakes, and needs the register
; parked; r1 is not.
.dir bwd
.pc 1
.expect run TPark 0
.expect back THalt 0
        PARK  r1
        HALT
