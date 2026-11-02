; The calling-convention example of spec/isa/isa.bend (call_prog, laws
; example_call_runs and example_call_back): main calls `r2 += r1` twice
; through SWAPBR with r1 = 3, so r2 = 6 and the link register r31 is back
; at 0.
.mem 4
.expect run THalt 19
.expect pc 7
.expect reg r1 3
.expect reg r2 6
.expect reg r31 0
.expect back TPc 19

        ADDI   r1, 3
        ADDI   r31, f - p1      ; offset to the entry
p1:     SWAPBR r31              ; call: BR = f - p1, r31 = 0
        ADDI   r31, fexit - p1  ; back from the return: r31 = 0 again
        ADDI   r31, f - p2
p2:     SWAPBR r31              ; second call site
        ADDI   r31, fexit - p2
        HALT
        HALT                    ; the code before f must not fall into it
f:      SWAPBR r31              ; entry: BR = 0, r31 = f - p
        ADD    r2, r1           ; body
        ADDI   r31, fexit - f   ; r31 = fexit - p
        NEG    r31              ; r31 = p - fexit
fexit:  SWAPBR r31              ; return: BR = p - fexit, r31 = 0
