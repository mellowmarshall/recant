; TZero: an instruction that would write r0.
.expect run TZero 1
.expect reg r1 1
.expect back TPc 1
        ADDI  r1, 1
        ADDI  r0, 1
        HALT
