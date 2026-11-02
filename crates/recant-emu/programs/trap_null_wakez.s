; TNull: WAKEZ needs its parked register 0.
.park r1, 1
.reg r1, 5
.expect run TNull 0
.expect back TPc 0
        WAKEZ r1
        HALT
