; TDecode backward: opcode 33 is illegal (30..32 are ROTL, ROTR, SLTUX).
; The run starts backward at 2, undoes the ADDI and stops on the illegal
; word.
.dir bwd
.pc 2
.reg r1, 1
.expect run TDecode 1
.expect reg r1 0
.expect back THalt 1
        .word 0x84000000    ; opcode 33
        ADDI  r1, 1
        HALT
