; TReg from the park flags: 32 registers but only 4 park flags, so r5 has
; no flag and does not exist.
.parks 4
.reg r5, 1
.expect run TReg 0
.expect back TPc 0
        ADD   r1, r5
        HALT
