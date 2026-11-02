; TPark: SLTUX reads rb, so the operand check rejects a parked rb.
.reg r1, 1
.park r2, 1
.expect run TPark 0
.expect reg r3 0
.expect back TPc 0
        SLTUX r3, r1, r2
        HALT
