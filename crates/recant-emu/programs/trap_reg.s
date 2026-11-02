; TReg: with 8 registers, r9 does not exist.
.regs 8
.expect run TReg 1
.expect back TPc 1
        ADDI  r1, 1
        ADD   r1, r9
        HALT
