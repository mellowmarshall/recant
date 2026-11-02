; BURN rd: rd := 0, a priced erasure and a horizon. The back run undoes
; the step after it and stops on the BURN (THorizon), on the machine just
; after the BURN.
.expect run THalt 3
.expect reg r1 0
.expect reg r2 1
.expect back THorizon 1
        ADDI  r1, 77
        BURN  r1
        ADDI  r2, 1
        HALT
