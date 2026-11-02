; TMem: a data address past the end of data memory (4 words).
.mem 4
.reg r1, 3
.expect run TMem 2
.expect reg r1 4
.expect mem 3 9
.expect back TPc 2
        EXCH  r2, [r1]      ; mem[3] = 0 <-> r2 = 9
        ADDI  r1, 1
        MXOR  r2, [r1]      ; address 4 is past the end
        HALT
.reg r2, 9
