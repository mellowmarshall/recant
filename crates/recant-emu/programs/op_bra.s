; BRA off26: BR := off, always. Jumps forward, back, and forward again;
; each lands on its CBRA.
.expect run THalt 7
.expect reg r1 1
.expect back TPc 7
s0:     BRA   t0            ; +3
t1:     CBRA  s1
s2:     BRA   t2            ; +3
t0:     CBRA  s0
s1:     BRA   t1            ; -3
t2:     CBRA  s2
        ADDI  r1, 1
        HALT
