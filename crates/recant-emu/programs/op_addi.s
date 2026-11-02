; ADDI rd, imm16: rd += sign-extended imm16.
.expect run THalt 5
.expect reg r1 -2
.expect reg r2 -1
.expect reg r3 -1
.expect back TPc 5
        ADDI r1, 5
        ADDI r1, -7         ; 5 - 7 = -2
        ADDI r2, 32767
        ADDI r2, -32768     ; 32767 - 32768 = -1
        ADDI r3, 0xffff     ; the field 0xffff sign-extends to -1
        HALT
