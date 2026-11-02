; THalt in both directions: the run starts backward at 2 and stops on the
; HALT at 0; the back run (forward) stops on the HALT at 2.
.dir bwd
.pc 2
.reg r1, 1
.expect run THalt 1
.expect reg r1 0
.expect pc 1
.expect back THalt 1
        HALT
        ADDI  r1, 1
        HALT
