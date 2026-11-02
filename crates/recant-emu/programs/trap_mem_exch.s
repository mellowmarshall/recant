; TMem: EXCH with an address past the end of data memory (2 words).
.mem 2
.reg r1, 2
.reg r2, 7
.expect run TMem 0
.expect back TPc 0
        EXCH  r2, [r1]
        HALT
