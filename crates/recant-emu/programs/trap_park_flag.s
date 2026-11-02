; TPark with a park flag of 3: neither live (0), parked at the peak (1)
; nor NullZero (2), so WAKE fails its own park-state check and the flag
; keeps its exact value.
.park r1, 3
.expect run TPark 0
.expect park r1 3
.expect back TPc 0
        WAKE  r1
        HALT
