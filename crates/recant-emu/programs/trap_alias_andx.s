; TAlias: ANDX needs rd different from rb.
.reg r1, 3
.reg r2, 5
.expect run TAlias 0
.expect back TPc 0
        ANDX  r1, r2, r1
        HALT
