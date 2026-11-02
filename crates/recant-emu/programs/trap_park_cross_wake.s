; TPark, cross-mode wake: WAKE needs flag 1 (parked at the peak); PARKZ
; made r1 NullZero (flag 2), so WAKE stops and the flag keeps its value.
.expect run TPark 1
.expect park r1 2
.expect back TPc 1
        PARKZ r1
        WAKE  r1
        HALT
