; TNull: PARKZ needs its register 0.
.reg r1, 5
.expect run TNull 0
.expect back TPc 0
        PARKZ r1
        HALT
