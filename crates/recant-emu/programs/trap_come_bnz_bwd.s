; TCome backward on a taken BNZ: its backward form is a come-from, which
; needs BR equal to its offset. Started backward at 3 with BR = 3 and r1 = 1,
; the step back lands on the BNZ at 0, whose offset is 2.
.dir bwd
.pc 3
.br 3
.reg r1, 1
.expect run TCome 0
.expect back THalt 0
        BNZ   r1, 2
        HALT
        HALT
        HALT
