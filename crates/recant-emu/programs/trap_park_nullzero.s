; TPark with flag 2: a NullZero register (parked by PARKZ) cannot be read
; or written either; the operand check needs the flag exactly 0.
.expect run TPark 1
.expect park r1 2
.expect back TPc 1
        PARKZ r1
        ADD   r2, r1
        HALT
