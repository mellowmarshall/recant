; TPark with a park flag of 2: neither parked (exactly 1) nor unparked
; (exactly 0), so WAKE fails its own parked check and the flag keeps its
; exact value.
.park r1, 2
.expect run TPark 0
.expect park r1 2
.expect back TPc 0
        WAKE  r1
        HALT
