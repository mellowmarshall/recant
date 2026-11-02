; TPc: running off the end of the program (no HALT).
.expect run TPc 2
.expect reg r1 3
.expect pc 2
.expect back TPc 2
        ADDI  r1, 1
        ADDI  r1, 2
