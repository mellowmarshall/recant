; TPark backward, cross-mode: the backward form of PARKZ wakes a NullZero
; register and needs flag 2; r1 is parked at the peak (flag 1). The run
; starts backward at 2 and undoes the ADDI first.
.dir bwd
.pc 2
.park r1, 1
.reg r2, 1
.expect run TPark 1
.expect reg r2 0
.expect park r1 1
.expect back THalt 1
        PARKZ r1
        ADDI  r2, 1
        HALT
