; TZero: CSWAP's second swapped register is a write target too.
.reg r1, 1
.reg r2, 5
.expect run TZero 0
.expect back TPc 0
        CSWAP r1, r2, r0
        HALT
