; TCome backward: the backward form of a come-from is a branch, which needs
; BR = 0. Started backward at 3 with BR = 1, the step back goes to 2, a
; CBNZ whose backward branch sees BR = 1. The back run (forward from 3)
; stops on the HALT there.
.dir bwd
.pc 3
.br 1
.reg r1, 1
.expect run TCome 0
.expect back THalt 0
        BNZ   r1, 2
        HALT
        CBNZ  r1, 2
        HALT
