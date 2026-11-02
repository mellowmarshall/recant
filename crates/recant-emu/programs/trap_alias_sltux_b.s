; TAlias: SLTUX rd, ra, rb needs rd different from rb.
.reg r1, 1
.reg r2, 2
.expect run TAlias 0
.expect reg r2 2
.expect back TPc 0
        SLTUX r2, r1, r2
        HALT
