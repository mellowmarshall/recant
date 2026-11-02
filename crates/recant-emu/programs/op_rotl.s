; ROTL rd, sh: rd := rotl(rd, sh), in place: bit i moves to bit
; (i + sh) mod 32. Backward, ROTL rotates right. sh = 0 is the identity.
.reg r1, 0x80000001
.reg r2, 0x12345678
.reg r3, 7
.reg r4, 1
.expect run THalt 4
.expect reg r1 3            ; bit 31 wraps around to bit 0
.expect reg r2 0x34567812
.expect reg r3 7
.expect reg r4 0x80000000
.expect back TPc 4
        ROTL r1, 1
        ROTL r2, 8
        ROTL r3, 0
        ROTL r4, 31
        HALT
