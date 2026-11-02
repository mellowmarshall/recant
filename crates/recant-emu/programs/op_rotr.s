; ROTR rd, sh: rd := rotr(rd, sh), in place: bit i moves to bit
; (i - sh) mod 32. Backward, ROTR rotates left. sh = 0 is the identity.
.reg r1, 3
.reg r2, 0x12345678
.reg r3, 7
.reg r4, 0x80000000
.expect run THalt 4
.expect reg r1 0x80000001   ; bit 0 wraps around to bit 31
.expect reg r2 0x78123456
.expect reg r3 7
.expect reg r4 1
.expect back TPc 4
        ROTR r1, 1
        ROTR r2, 8
        ROTR r3, 0
        ROTR r4, 31
        HALT
