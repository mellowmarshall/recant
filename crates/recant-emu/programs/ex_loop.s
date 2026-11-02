; The come-from loop example of spec/isa/isa.bend (ex_prog, laws
; example_runs and example_back): r1 := 5, then r2 += r1 and r1 -= 1 until
; r1 is 0, so r2 = 15. The come-from at the loop top tests r2, which is 0
; only on entry.
.mem 4
.expect run THalt 21
.expect pc 5
.expect reg r1 0
.expect reg r2 15
.expect back TPc 21

        ADDI  r1, 5
top:    CBNZ  r2, back      ; loop top: came from `back` iff r2 != 0
        ADD   r2, r1
        ADDI  r1, -1
back:   BNZ   r1, top       ; back to `top` while r1 != 0
        HALT
