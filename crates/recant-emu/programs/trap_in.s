; TIn: IN_EXCH with the input stream used up. The back run stops at once on
; the IN_EXCH that ran (a horizon).
.input 7
.expect run TIn 1
.expect reg r1 7
.expect back THorizon 0
        IN_EXCH r1
        IN_EXCH r2          ; no input left
        HALT
