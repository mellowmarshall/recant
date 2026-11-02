; CSWAP rc, ra, rb: exchange ra and rb if rc != 0 (a Fredkin gate). The
; control may be r0, which reads 0.
.reg r1, 1
.reg r2, 10
.reg r3, 20
.expect run THalt 3
.expect reg r2 20
.expect reg r3 10
.expect back TPc 3
        CSWAP r1, r2, r3    ; r1 != 0: exchanged
        CSWAP r4, r2, r3    ; r4 = 0: unchanged
        CSWAP r0, r2, r3    ; r0 reads 0: unchanged
        HALT
