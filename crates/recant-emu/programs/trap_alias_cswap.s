; TAlias: CSWAP's control must differ from both swapped registers.
.reg r1, 1
.expect run TAlias 0
.expect back TPc 0
        CSWAP r1, r1, r2
        HALT
