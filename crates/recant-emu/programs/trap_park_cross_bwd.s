; TPark backward, cross-mode: the backward form of PARK wakes from the
; peak and needs flag 1; r1 is NullZero (flag 2). The run starts backward
; at 2 and undoes the ADDI first.
.dir bwd
.pc 2
.park r1, 2
.reg r2, 1
.expect run TPark 1
.expect reg r2 0
.expect park r1 2
.expect back THalt 1
        PARK  r1
        ADDI  r2, 1
        HALT
