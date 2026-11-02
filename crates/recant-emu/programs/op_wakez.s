; WAKEZ rd: wake a parked rd that is 0. Backward, WAKEZ parks it (and
; checks it is 0).
.park r3, 1
.expect run THalt 2
.expect park r3 0
.expect reg r3 2
.expect back TPc 2
        WAKEZ r3
        ADDI  r3, 2
        HALT
