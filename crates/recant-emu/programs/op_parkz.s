; PARKZ rd: park rd, which must be 0. Backward, PARKZ wakes it (and checks
; it is still 0).
.reg r3, 8
.expect run THalt 2
.expect reg r3 0
.expect reg r4 8
.expect park r3 1
.expect back TPc 2
        SWAP  r3, r4        ; r3 = 0, r4 = 8
        PARKZ r3
        HALT
