; SWAPBR rd: exchange BR and rd, with any BR. A jump through SWAPBR lands
; on a SWAPBR, which takes the offset back into the register.
.reg r5, 3
.expect run THalt 2
.expect reg r5 3
.expect br 0
.expect back TPc 2
        SWAPBR r5           ; 0: BR = 3, r5 = 0: jump to 3
        HALT                ; 1: skipped
        HALT                ; 2: skipped
        SWAPBR r5           ; 3: BR = 0, r5 = 3
        HALT
