; TPark: PARK needs a live register (flag 0); r1 is NullZero (flag 2), so
; PARK must not move it to the peak directly.
.park r1, 2
.expect run TPark 0
.expect park r1 2
.expect back TPc 0
        PARK  r1
        HALT
