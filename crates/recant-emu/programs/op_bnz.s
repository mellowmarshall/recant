; BNZ rs, off16: if rs != 0, BR := off (a jump to the come-from at the
; target). Taken and not taken; the come-from records which way it came.
.reg r1, 1
.expect run THalt 5
.expect reg r2 7
.expect br 0
.expect back TPc 5
from1:  BNZ   r1, to1       ; r1 != 0: taken, BR = 2
        ADDI  r2, 100       ; skipped
to1:    CBNZ  r1, from1     ; came from from1: BR = 2 becomes 0
from2:  BNZ   r3, to2       ; r3 = 0: not taken
        ADDI  r2, 7
to2:    CBNZ  r3, from2     ; r3 = 0: fell through, BR must be 0
        HALT
