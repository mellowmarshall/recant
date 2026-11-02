; TAlias: SLLX rd, ra, sh needs rd different from ra.
.reg r1, 1
.expect run TAlias 0
.expect back TPc 0
        SLLX  r1, r1, 3
        HALT
