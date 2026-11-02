; TZero backward: the backward ADDI also writes its register.
.dir bwd
.pc 1
.expect run TZero 0
.expect back THalt 0
        ADDI  r0, 1
        HALT
