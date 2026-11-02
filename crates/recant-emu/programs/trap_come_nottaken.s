; TCome on a come-from that is not taken (r1 = 0): it then needs BR = 0,
; but the BRA landed on it with BR = 2.
.expect run TCome 1
.expect br 2
.expect back TPc 1
        BRA   2
        HALT
        CBNZ  r1, 2
        HALT
