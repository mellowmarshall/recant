; TPark: a parked register cannot be read or written.
.expect run TPark 2
.expect park r1 1
.expect back TPc 2
        ADDI  r1, 5
        PARK  r1
        ADD   r2, r1
        HALT
