; The nested-call example of spec/isa/isa.bend (nest_prog, laws
; example_nest_runs and example_nest_back): main calls f, f saves its link
; on the stack (r30 is the stack pointer) and calls g. With r1 = 3, f does
; r2 += r1 and g does r3 += r2; r30, r31 and the stack end at 0.
.mem 4
.expect run THalt 23
.expect pc 4
.expect reg r1 3
.expect reg r2 3
.expect reg r3 3
.expect reg r30 0
.expect reg r31 0
.expect mem 1 0
.expect back TPc 23

        ADDI   r1, 3
        ADDI   r31, f - p1
p1:     SWAPBR r31              ; call f
        ADDI   r31, fexit - p1
        HALT
f:      SWAPBR r31              ; f's entry
        ADD    r2, r1
        ADDI   r30, 1           ; next slot (it holds 0)
        EXCH   r31, [r30]       ; slot = link, r31 = 0
        ADDI   r31, g - p2
p2:     SWAPBR r31              ; call g
        ADDI   r31, gexit - p2
        EXCH   r31, [r30]       ; take the link back
        ADDI   r30, -1
        ADDI   r31, fexit - f
        NEG    r31
fexit:  SWAPBR r31              ; f's exit
g:      SWAPBR r31              ; g's entry
        ADD    r3, r2
        ADDI   r31, gexit - g
        NEG    r31
gexit:  SWAPBR r31              ; g's exit
