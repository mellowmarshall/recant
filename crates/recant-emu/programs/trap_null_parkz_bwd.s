; TNull backward: the backward form of PARKZ wakes, and needs the parked
; register 0.
.dir bwd
.pc 1
.park r1, 1
.reg r1, 5
.expect run TNull 0
.expect back THalt 0
        PARKZ r1
        HALT
