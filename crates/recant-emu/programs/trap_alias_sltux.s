; TAlias: SLTUX rd, ra, rb needs rd different from ra.
.reg r1, 1
.reg r2, 2
.expect run TAlias 0
.expect reg r1 1
.expect back TPc 0
        SLTUX r1, r1, r2
        HALT
