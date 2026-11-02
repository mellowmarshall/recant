; TPark: ROTL names rd, so the operand check rejects a parked rd (here
; parked at the peak, flag 1).
.park r1, 1
.reg r1, 6
.expect run TPark 0
.expect reg r1 6
.expect back TPc 0
        ROTL  r1, 4
        HALT
