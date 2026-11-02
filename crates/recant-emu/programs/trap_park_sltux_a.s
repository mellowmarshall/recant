; TPark: SLTUX reads ra, so the operand check rejects a parked ra.
.park r1, 1
.reg r2, 2
.expect run TPark 0
.expect reg r3 0
.expect back TPc 0
        SLTUX r3, r1, r2
        HALT
