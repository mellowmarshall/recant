; THorizon: the back run reverses the two steps after the OUT_COMMIT and
; stops on it; the output log keeps the committed word.
.expect run THalt 3
.expect out 0
.expect back THorizon 2
        OUT_COMMIT r0
        ADDI       r1, 1
        ADDI       r2, 2
        HALT
