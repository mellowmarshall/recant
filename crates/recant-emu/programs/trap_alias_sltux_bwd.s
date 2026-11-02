; TAlias backward: SLTUX has the same checks in both directions.
.dir bwd
.pc 1
.reg r1, 1
.expect run TAlias 0
.expect back THalt 0
        SLTUX r1, r2, r1
        HALT
