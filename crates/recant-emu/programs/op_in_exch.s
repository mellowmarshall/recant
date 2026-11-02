; IN_EXCH rd: rd := the next input word (rd must be 0); a horizon. The
; back run stops on the last IN_EXCH.
.input 5, 6
.expect run THalt 4
.expect reg r1 5
.expect reg r2 11
.expect reg r3 6
.expect back THorizon 1
        IN_EXCH r1
        ADD     r2, r1
        IN_EXCH r3
        ADD     r2, r3
        HALT
