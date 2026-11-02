; CBRA off26: the come-from of a BRA; it requires BR = off and clears BR.
; Numeric offsets: forward over a word, back, then forward again.
.expect run THalt 7
.expect reg r1 2
.expect back TPc 7
        BRA   4             ; 0: to 4
        ADDI  r1, 100       ; 1: skipped
        CBRA  -3            ; 2: from 5
        BRA   3             ; 3: to 6
        CBRA  4             ; 4: from 0
        BRA   -3            ; 5: to 2
        CBRA  3             ; 6: from 3
        ADDI  r1, 2
        HALT
