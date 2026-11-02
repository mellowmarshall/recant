; TNull backward: the backward form of WAKEZ parks, and needs the register
; 0.
.dir bwd
.pc 1
.reg r1, 5
.expect run TNull 0
.expect back THalt 0
        WAKEZ r1
        HALT
