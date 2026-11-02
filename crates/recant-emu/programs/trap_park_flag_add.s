; TPark with a park flag of 2 (NullZero) on an ordinary instruction:
; "unparked" means the flag is exactly 0, so ADD on r1 stops.
.park r1, 2
.reg r1, 4
.expect run TPark 0
.expect back TPc 0
        ADD   r2, r1
        HALT
