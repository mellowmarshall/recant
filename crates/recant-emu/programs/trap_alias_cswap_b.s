; TAlias: CSWAP's control must differ from rb.
.reg r2, 1
.expect run TAlias 0
.expect back TPc 0
        CSWAP r2, r1, r2
        HALT
