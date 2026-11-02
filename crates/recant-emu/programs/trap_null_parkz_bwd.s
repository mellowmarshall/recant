; TNull backward: the backward form of PARKZ wakes a NullZero register
; (flag 2), and needs it 0.
.dir bwd
.pc 1
.park r1, 2
.reg r1, 5
.expect run TNull 0
.expect back THalt 0
        PARKZ r1
        HALT
