; EXCH rd, [ra]: exchange rd and the data word at the address in ra.
.mem 4
.data 2, 99
.reg r1, 2
.reg r2, 5
.expect run THalt 3
.expect reg r2 0
.expect mem 2 5
.expect mem 3 99
.expect back TPc 3
        EXCH r2, [r1]       ; r2 = 99, mem[2] = 5
        ADDI r1, 1
        EXCH r2, [r1]       ; r2 = 0, mem[3] = 99
        HALT
