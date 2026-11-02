; SLTUX rd, ra, rb: rd ^= (ra <u rb ? 1 : 0), an unsigned compare (as
; core.bend's ELt). After ADD ra, rb the carry out is (ra <u rb).
.reg r1, 1
.reg r2, 0xffffffff
.reg r3, 0xfffffffe
.reg r4, 5
.reg r9, 1
.expect run THalt 6
.expect reg r5 1            ; 1 <u 0xffffffff (signed, 1 < -1 is false)
.expect reg r6 0            ; 0xffffffff <u 1 is false (signed, -1 < 1)
.expect reg r7 0            ; 5 <u 5 is false; ra = rb is allowed
.expect reg r3 3
.expect reg r8 1            ; the carry out of 0xfffffffe + 5
.expect reg r9 0            ; rd ^= 1: 1 becomes 0
.expect back TPc 6
        SLTUX r5, r1, r2
        SLTUX r6, r2, r1
        SLTUX r7, r4, r4
        ADD   r3, r4        ; 0xfffffffe + 5 = 3, carry out 1
        SLTUX r8, r3, r4    ; carry = (3 <u 5)
        SLTUX r9, r1, r2
        HALT
