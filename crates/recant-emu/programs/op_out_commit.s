; OUT_COMMIT rs: append rs to the output log; a horizon. The back run
; stops on the last OUT_COMMIT.
.expect run THalt 5
.expect out 3, 7
.expect reg r2 7
.expect back THorizon 1
        ADDI       r1, 3
        OUT_COMMIT r1
        ADDI       r1, 4
        OUT_COMMIT r1
        XOR        r2, r1
        HALT
