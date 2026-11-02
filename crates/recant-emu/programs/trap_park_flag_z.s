; TPark with a park flag of 3: WAKEZ needs exactly 2, so it stops and the
; flag keeps its exact value.
.park r1, 3
.expect run TPark 0
.expect park r1 3
.expect back TPc 0
        WAKEZ r1
        HALT
