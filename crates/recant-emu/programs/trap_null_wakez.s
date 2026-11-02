; TNull: WAKEZ needs its NullZero register 0.
.park r1, 2
.reg r1, 5
.expect run TNull 0
.expect back TPc 0
        WAKEZ r1
        HALT
