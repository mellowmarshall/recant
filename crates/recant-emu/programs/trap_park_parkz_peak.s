; TPark: PARKZ needs a live register (flag 0); r1 is parked at the peak
; (flag 1) and 0, so PARKZ must not move it to NullZero directly.
.park r1, 1
.expect run TPark 0
.expect park r1 1
.expect back TPc 0
        PARKZ r1
        HALT
