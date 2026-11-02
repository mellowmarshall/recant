; Check order: TReg (every operand) comes before TPark: r1 is parked, but
; r9 does not exist.
.regs 8
.park r1, 1
.expect run TReg 0
.expect back TPc 0
        ADD   r1, r9
        HALT
