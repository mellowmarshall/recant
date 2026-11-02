; Check order: TPark (an operand check) comes before TCome: the jump lands
; on an instruction that names a parked register.
.park r2, 1
.expect run TPark 1
.expect br 2
.expect back TPc 1
        BRA   2
        HALT
        ADDI  r2, 1
        HALT
