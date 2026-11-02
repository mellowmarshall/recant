; TCome backward on a BRA: its backward form is a come-from, which needs BR
; equal to its offset. Started backward at 3 with BR = 3, the step back
; lands on the BRA at 0, whose offset is 2.
.dir bwd
.pc 3
.br 3
.expect run TCome 0
.expect back THalt 0
        BRA   2
        HALT
        HALT
        HALT
