; TAlias: EXCH rd, [ra] needs rd different from ra.
.mem 4
.reg r1, 1
.expect run TAlias 0
.expect back TPc 0
        EXCH  r1, [r1]
        HALT
