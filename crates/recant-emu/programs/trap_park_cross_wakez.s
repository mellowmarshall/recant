; TPark, cross-mode wake: WAKEZ needs flag 2 (NullZero); PARK parked r1
; at the peak (flag 1), so WAKEZ stops although r1 is 0.
.expect run TPark 1
.expect park r1 1
.expect back TPc 1
        PARK  r1
        WAKEZ r1
        HALT
